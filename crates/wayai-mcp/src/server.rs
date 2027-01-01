mod annotations;
mod apps;
mod inputs;
mod recordings;
mod timing;
mod visual;

use std::sync::Arc;
use std::time::Duration;

use crate::record_call::RecordedCall;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ContentBlock, Implementation, InitializeRequestParams,
    InitializeResult, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use serde_json::Value;
use wayai_core::{Resolution, SessionError};
use wayai_sessions::SessionRegistry;

use crate::golden_store::GoldenStore;
use crate::params::{
    Action, AnnotationsParams, AppIdParams, AssertScreenParams, ClickParams, ClickTextParams,
    DragParams, FindTextParams, FrameStatsParams, KeyParams, LaunchParams, LogsParams, PinchParams,
    PointParams, RecordingParams, ReplayParams, ReplyAnnotationParams, SaveGoldenParams,
    ScreenshotParams, ScrollParams, SetResolutionParams, SwipeParams, TypeTextParams,
    WaitForChangeParams, WaitParams, WaitUntilSettledParams,
};
use crate::session_backing::SessionBacking;
use crate::session_request;
use crate::shared::Shared;
use crate::text_finder::TextFinder;
use crate::tool_result::{ToolResult, failure, text};

/// Longest any wait tool may block.
const MAX_WAIT_MS: u64 = 60_000;
/// Default per-channel tolerance for visual assertions.
const DEFAULT_TOLERANCE: u8 = 8;

const INSTRUCTIONS: &str = "\
wayai is a Wayland compositor you operate. It shows exactly one app at a time, filling the \
whole screen, so there is no overlap, focus or window placement to reason about.

Coordinates: a pixel in a full-size screenshot is the point to click. All pointer tools take \
output pixels, origin top-left.

Typical loop: launch an app, take a screenshot, act with click/type_text/key, take another \
screenshot to check the result. Input and app actions accept screenshot_ms: 200 for a \
single screenshot after completion, or [0,150,500] for a short time-lapse. \
Launching another app puts it on top (or behind, with \
background); switch_to brings an app back to the front. When an effect takes time (an app starting, a page \
loading), use wait_until_settled (or wait_for_change) before the screenshot instead of \
guessing a delay. If an app crashes or misbehaves, read its logs. When the top app exits, \
the one below is shown again.

A person may watch in the viewer and draw annotations for you. When a tool result says \
annotations are waiting, call `annotations` to read them; screenshots show unread markup for \
the same app and size in red unless you pass annotations: false. Answer with `reply_annotation`: \
the person sees your message in the viewer; resolve the batch once you have dealt with it.

A person can take the controls in the viewer (Drive). This cancels queued input and may \
interrupt a gesture after part of it reached the app. While they have control, your input \
tools are refused with an error saying so: wait with wait, wait_for_change or \
wait_until_settled instead of retrying; screenshots and other read-only tools keep working. \
When they are done, the next tool result tells you, and you should look at the screen again. \
They may also resize the screen to fit their window; the next tool result then gives the new \
size.

Your pointer and keyboard exist only inside wayai and never touch the host machine.";

/// The MCP tools. One instance per MCP connection; backed either by a fixed compositor or
/// by its own compositor session from a [`SessionRegistry`].
#[derive(Clone)]
pub struct WayaiServer {
    backing: SessionBacking,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl WayaiServer {
    #[must_use]
    pub fn new(shared: Shared) -> Self {
        Self {
            backing: SessionBacking::fixed(shared),
            tool_router: Self::tool_router(),
        }
    }

    /// Creates a server that acquires its own compositor session from `registry` on MCP
    /// `initialize` and releases it when the connection ends.
    #[must_use]
    pub fn managed(
        registry: Arc<SessionRegistry>,
        goldens: Arc<GoldenStore>,
        finder: TextFinder,
    ) -> Self {
        Self {
            backing: SessionBacking::managed(registry, goldens, finder),
            tool_router: Self::tool_router(),
        }
    }

    fn active(&self) -> Result<Shared, String> {
        self.backing.shared()
    }

    async fn invoke<P>(
        &self,
        params: P,
        run: impl AsyncFnOnce(&Shared, P) -> ToolResult,
    ) -> ToolResult {
        match self.active() {
            Ok(shared) => run(&shared, params).await,
            Err(err) => failure(err),
        }
    }

    #[tool(
        description = "Screenshot of the visible app, as PNG. Full size by default, where image \
                       pixels equal input coordinates. Includes the agent cursor once the \
                       pointer has been used."
    )]
    async fn screenshot(
        &self,
        Parameters(params): Parameters<ScreenshotParams>,
        extensions: rmcp::model::Extensions,
    ) -> ToolResult {
        self.invoke(params, async |shared, params| {
            visual::screenshot(shared, params, extensions).await
        })
        .await
    }

    #[tool(description = "Click at a point, in output pixels.")]
    async fn click(&self, Parameters(action): Parameters<Action<ClickParams>>) -> ToolResult {
        self.invoke(action, inputs::click).await
    }

    #[tool(description = "Double-click at a point, in output pixels.")]
    async fn double_click(
        &self,
        Parameters(action): Parameters<Action<ClickParams>>,
    ) -> ToolResult {
        self.invoke(action, inputs::double_click).await
    }

    #[tool(description = "Press a button at one point, move to another in steps, release.")]
    async fn drag(&self, Parameters(action): Parameters<Action<DragParams>>) -> ToolResult {
        self.invoke(action, inputs::drag).await
    }

    #[tool(
        description = "Find UI elements by their text, e.g. a button or menu label: in the \
                       visible app's accessibility tree (exact names and roles) when it has \
                       one, else by OCR of the screen. Returns each match's box and center, \
                       best first. Use it to locate things without guessing pixels."
    )]
    async fn find_text(&self, Parameters(params): Parameters<FindTextParams>) -> ToolResult {
        self.invoke(params, inputs::find_text).await
    }

    #[tool(
        description = "Click a UI element by its text, e.g. click_text(text: \"Save\"): finds \
                       it like find_text and clicks its center. Exact matches beat partial \
                       ones and an open menu's items beat the rest; if several still fit, it \
                       lists them so you can pass index or role."
    )]
    async fn click_text(
        &self,
        Parameters(action): Parameters<Action<ClickTextParams>>,
    ) -> ToolResult {
        self.invoke(action, inputs::click_text).await
    }

    #[tool(
        description = "Tap the touchscreen with one finger. For touch-first apps such as the \
                       Android emulator; desktop apps usually want click."
    )]
    async fn tap(&self, Parameters(action): Parameters<Action<PointParams>>) -> ToolResult {
        self.invoke(action, inputs::tap).await
    }

    #[tool(
        description = "Slide one finger across the touchscreen, e.g. to scroll a list, \
                       swipe between pages or open a drawer. Short durations fling."
    )]
    async fn swipe(&self, Parameters(action): Parameters<Action<SwipeParams>>) -> ToolResult {
        self.invoke(action, inputs::swipe).await
    }

    #[tool(
        description = "Pinch with two fingers on a horizontal line through a center point: \
                       spreading them (to_distance > from_distance) zooms in, closing them \
                       zooms out."
    )]
    async fn pinch(&self, Parameters(action): Parameters<Action<PinchParams>>) -> ToolResult {
        self.invoke(action, inputs::pinch).await
    }

    #[tool(description = "Scroll with the mouse wheel at a point. dy > 0 scrolls down.")]
    async fn scroll(&self, Parameters(action): Parameters<Action<ScrollParams>>) -> ToolResult {
        self.invoke(action, inputs::scroll).await
    }

    #[tool(
        name = "move",
        description = "Move the pointer to a point without clicking (hover)."
    )]
    async fn move_pointer(
        &self,
        Parameters(action): Parameters<Action<PointParams>>,
    ) -> ToolResult {
        self.invoke(action, inputs::move_pointer).await
    }

    #[tool(description = "Type text into the visible app, as key presses.")]
    async fn type_text(
        &self,
        Parameters(action): Parameters<Action<TypeTextParams>>,
    ) -> ToolResult {
        self.invoke(action, inputs::type_text).await
    }

    #[tool(description = "Press a key or key combo, e.g. \"Return\" or \"ctrl+s\".")]
    async fn key(&self, Parameters(action): Parameters<Action<KeyParams>>) -> ToolResult {
        self.invoke(action, inputs::key).await
    }

    #[tool(
        description = "Start an app. It goes on top of any running apps and is shown as soon as \
                       it opens a window. Returns its id for logs, kill and restart."
    )]
    async fn launch(&self, Parameters(action): Parameters<Action<LaunchParams>>) -> ToolResult {
        self.invoke(action, apps::launch).await
    }

    #[tool(
        description = "Running apps, oldest first. Exited apps drop off this list, but their \
                       logs and exit status stay readable by id (for the 16 most recent exits)."
    )]
    async fn list_apps(&self) -> ToolResult {
        self.invoke((), apps::list_apps).await
    }

    #[tool(
        description = "The end of an app's stdout and stderr, and its exit status. Kept after \
                       the app exits, so crash output can still be read."
    )]
    async fn logs(&self, Parameters(params): Parameters<LogsParams>) -> ToolResult {
        self.invoke(params, apps::logs).await
    }

    #[tool(
        description = "Bring a running app to the front, making it the visible app. Use it for \
                       apps launched in the background or covered by a later launch."
    )]
    async fn switch_to(&self, Parameters(action): Parameters<Action<AppIdParams>>) -> ToolResult {
        self.invoke(action, apps::switch_to).await
    }

    #[tool(
        description = "Give a running app (the visible one by default) a new screen size, \
                       e.g. \"1920x1080\": its windows are resized as if it had been launched \
                       at that size, and if it is visible the screen, screenshots and input \
                       coordinates switch to it at once. Take a screenshot afterwards. Returns \
                       the app."
    )]
    async fn set_resolution(
        &self,
        Parameters(action): Parameters<Action<SetResolutionParams>>,
    ) -> ToolResult {
        self.invoke(action, apps::set_resolution).await
    }

    #[tool(description = "Stop an app and its child processes. Waits until it has exited.")]
    async fn kill(&self, Parameters(action): Parameters<Action<AppIdParams>>) -> ToolResult {
        self.invoke(action, apps::kill).await
    }

    #[tool(
        description = "Stop an app if it is running and start it again with the same command. \
                       Keeps the same id; logs start fresh."
    )]
    async fn restart(&self, Parameters(action): Parameters<Action<AppIdParams>>) -> ToolResult {
        self.invoke(action, apps::restart).await
    }

    #[tool(description = "Wait a fixed time, e.g. for an app to finish starting.")]
    async fn wait(&self, Parameters(params): Parameters<WaitParams>) -> ToolResult {
        if params.ms > MAX_WAIT_MS {
            return failure(format!("wait at most {MAX_WAIT_MS} ms per call"));
        }
        tokio::time::sleep(Duration::from_millis(params.ms)).await;
        text(format!("Waited {} ms.", params.ms))
    }

    #[tool(
        description = "Wait until the screen stops changing: the visible app has drawn no \
                       frame that changed more than a few pixels for quiet_ms. Use it after \
                       an action that starts an animation, a page load or an app launch, \
                       instead of a fixed wait. Cheap: it watches the app's frames, not \
                       screenshots."
    )]
    async fn wait_until_settled(
        &self,
        Parameters(params): Parameters<WaitUntilSettledParams>,
    ) -> ToolResult {
        self.invoke(params, timing::wait_until_settled).await
    }

    #[tool(
        description = "How an app has been drawing: frame rate and frames over the last few \
                       seconds, jank (frames much later than usual) and the longest stall, \
                       time from launch to first frame, and time since its last frame. \
                       Defaults to the visible app."
    )]
    async fn frame_stats(&self, Parameters(params): Parameters<FrameStatsParams>) -> ToolResult {
        self.invoke(params, timing::frame_stats).await
    }

    #[tool(
        description = "Wait until the screen changes compared to when this is called, e.g. \
                       after an action that takes effect later. Returns how long it took, \
                       or that nothing changed before the timeout."
    )]
    async fn wait_for_change(
        &self,
        Parameters(params): Parameters<WaitForChangeParams>,
    ) -> ToolResult {
        self.invoke(params, timing::wait_for_change).await
    }

    #[tool(
        description = "Annotations the user drew in the viewer and sent to you: boxes, \
                       arrows, pen strokes, highlights and comments, each batch with the \
                       frame it was drawn on (markup in red). By default returns only unread \
                       batches and marks them read."
    )]
    async fn annotations(&self, Parameters(params): Parameters<AnnotationsParams>) -> ToolResult {
        self.active()
            .as_ref()
            .map_or_else(failure, |shared| annotations::annotations(shared, &params))
    }

    #[tool(
        description = "Answer an annotation batch: a short message the user sees next to it in \
                       the viewer, and/or resolve: true to mark it done. Use it to say what you \
                       changed, or to ask when the annotation is unclear."
    )]
    async fn reply_annotation(
        &self,
        Parameters(params): Parameters<ReplyAnnotationParams>,
    ) -> ToolResult {
        self.active().as_ref().map_or_else(failure, |shared| {
            annotations::reply_annotation(shared, params)
        })
    }

    #[tool(
        description = "Save the screen (or a region of it) as a golden screenshot, to check \
                       later with assert_screen, e.g. after a change or in another session. \
                       The agent cursor is left out. Goldens are files that persist."
    )]
    async fn save_golden(&self, Parameters(params): Parameters<SaveGoldenParams>) -> ToolResult {
        self.invoke(params, visual::save_golden).await
    }

    #[tool(
        description = "Check the screen against a golden screenshot saved with save_golden, \
                       pixel by pixel (the agent cursor is left out). Fails with the number \
                       and location of differing pixels and an image: golden | current | \
                       differences in red. Use timeout_ms to wait for the screen to match, \
                       and ignore for parts that change on their own."
    )]
    async fn assert_screen(
        &self,
        Parameters(params): Parameters<AssertScreenParams>,
    ) -> ToolResult {
        self.invoke(params, visual::assert_screen).await
    }

    #[tool(description = "The golden screenshots saved with save_golden, and where they are kept.")]
    async fn list_goldens(&self) -> ToolResult {
        self.active()
            .as_ref()
            .map_or_else(failure, visual::list_goldens)
    }

    #[tool(
        description = "Start recording the session: the screen as video frames plus a \
                       timeline of your tool calls and the user's annotations. Screenshots \
                       you take become checkpoints. Automatically stops after \
                       max_duration_secs (default 120 s = 2 minutes) if stop_recording is \
                       not called. Watch it in the viewer under /view/recordings, and \
                       replay it later as a regression test."
    )]
    async fn start_recording(&self, Parameters(params): Parameters<RecordingParams>) -> ToolResult {
        self.invoke(params, recordings::start_recording).await
    }

    #[tool(description = "Stop the recording started with start_recording.")]
    async fn stop_recording(&self) -> ToolResult {
        self.active()
            .as_ref()
            .map_or_else(failure, recordings::stop_recording)
    }

    #[tool(description = "The saved recordings, and the one in progress if any.")]
    async fn list_recordings(&self) -> ToolResult {
        self.active()
            .as_ref()
            .map_or_else(failure, recordings::list_recordings)
    }

    #[tool(
        description = "Replay a recording as a regression test: run its actions again \
                       (launches, clicks, typing, keys, app switching), waiting for the screen \
                       to settle between them, and compare every screenshot taken while \
                       recording with the screen now. Reports the checks that failed, with \
                       an image of the first difference. Starts from an empty screen."
    )]
    async fn replay(&self, Parameters(params): Parameters<ReplayParams>) -> ToolResult {
        self.invoke(params, async |shared, params| {
            recordings::replay(self, shared, params).await
        })
        .await
    }

    /// Replays a recording outside an MCP session, for `wayai --replay`, with the default
    /// timeouts and tolerance.
    ///
    /// # Errors
    /// Only internal errors; a failed replay is a result with `is_error` set.
    pub async fn run_replay(&self, name: &str) -> ToolResult {
        let params = ReplayParams {
            name: name.to_owned(),
            checkpoint_timeout_ms: None,
            tolerance: None,
            kill_running: None,
        };
        self.replay(Parameters(params)).await
    }

    /// Runs a recorded tool call again, for `replay`. `None` for calls a replay skips:
    /// ones that only look (screenshots, lists, logs, stats) or concern annotations,
    /// goldens or recordings.
    pub(crate) async fn replay_step(&self, tool: &str, mut args: Value) -> Option<ToolResult> {
        // Replay checks explicit checkpoints; inline previews are for the caller only.
        if let Some(fields) = args.as_object_mut() {
            fields.remove("screenshot_ms");
        }
        macro_rules! run {
            ($method:ident) => {
                match serde_json::from_value(args) {
                    Ok(params) => self.$method(Parameters(params)).await,
                    Err(err) => failure(format!("recorded arguments no longer fit: {err}")),
                }
            };
        }
        Some(match tool {
            "launch" => run!(launch),
            "click" => run!(click),
            "double_click" => run!(double_click),
            "drag" => run!(drag),
            "scroll" => run!(scroll),
            "tap" => run!(tap),
            "click_text" => run!(click_text),
            "swipe" => run!(swipe),
            "pinch" => run!(pinch),
            "move" => run!(move_pointer),
            "type_text" => run!(type_text),
            "key" => run!(key),
            "switch_to" => run!(switch_to),
            "set_resolution" => run!(set_resolution),
            "kill" => run!(kill),
            "restart" => run!(restart),
            "wait" => run!(wait),
            "wait_for_change" => run!(wait_for_change),
            "wait_until_settled" => run!(wait_until_settled),
            "assert_screen" => run!(assert_screen),
            _ => return None,
        })
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for WayaiServer {
    /// Acquires a dedicated compositor session (or attaches to a named one via
    /// `?session=NAME` / `X-Wayai-Session`) when backed by a [`SessionRegistry`].
    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, ErrorData> {
        let requested = session_request::requested_name(&context.extensions);
        let client =
            (!request.client_info.name.is_empty()).then(|| request.client_info.name.clone());
        let session_id = self
            .backing
            .initialize(requested.as_deref(), client)
            .await
            .map_err(|err| session_error(&err))?;
        context.peer.set_peer_info(request.clone());
        let mut result = self.negotiate_initialize(&request)?;
        if let Some(id) = session_id {
            let note = format!(
                "\n\nYour wayai session id is {id:?} (watch in the viewer at /view/sessions/{id})."
            );
            result.instructions = Some(match result.instructions {
                Some(existing) => format!("{existing}{note}"),
                None => note,
            });
        }
        Ok(result)
    }

    /// Runs the tool, then tells the agent about annotations it has not read yet.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let requested = session_request::requested_name(&context.extensions);
        let client = context
            .peer
            .peer_info()
            .map(|info| info.client_info.name.clone())
            .filter(|name| !name.is_empty());
        self.backing
            .initialize(requested.as_deref(), client)
            .await
            .map_err(|err| session_error(&err))?;
        let tool = request.name.to_string();
        let mut context = context;
        let recording = self.active().ok().and_then(|shared| {
            RecordedCall::begin(&shared.recorder, &request, &mut context.extensions)
        });
        let context = ToolCallContext::new(self, request, context);
        let mut response = self.tool_router.call(context).await?;
        if let (Some(call), CallToolResponse::Complete(result)) = (recording, &response) {
            call.finish(result);
        }
        let Ok(shared) = self.active() else {
            return Ok(response);
        };
        let unread = shared.annotations.unread_ids();
        if tool != "annotations"
            && !unread.is_empty()
            && let CallToolResponse::Complete(result) = &mut response
        {
            result
                .content
                .push(ContentBlock::text(unread_note(&unread)));
        }
        if let CallToolResponse::Complete(result) = &mut response
            && shared.drive.take_notice()
        {
            result.content.push(ContentBlock::text(DRIVE_NOTICE));
        }
        if let CallToolResponse::Complete(result) = &mut response
            && let Some(size) = shared.drive.take_resize_notice()
        {
            result.content.push(ContentBlock::text(resize_notice(size)));
        }
        Ok(response)
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("wayai", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

fn session_error(err: &SessionError) -> ErrorData {
    match err {
        SessionError::InvalidName(_) => ErrorData::invalid_params(err.to_string(), None),
        _ => ErrorData::internal_error(err.to_string(), None),
    }
}

/// Added to the first tool result after a person's Drive mode ended.
const DRIVE_NOTICE: &str = "A person drove the app from the viewer since your last action, so \
the screen and the app's state may have changed. Take a screenshot and look again before acting.";

/// Added to the first tool result after a person resized the screen from the viewer.
fn resize_notice(size: Resolution) -> String {
    format!(
        "The person resized the screen to {size} from the viewer; screenshots and input \
         coordinates now use that size. Take a screenshot before acting."
    )
}

fn unread_note(unread: &[u32]) -> String {
    let ids: Vec<String> = unread.iter().map(|id| format!("#{id}")).collect();
    format!(
        "The user sent annotation batch(es) {} in the viewer. Call `annotations` to read them.",
        ids.join(", ")
    )
}

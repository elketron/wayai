use std::fmt::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    InitializeRequestParams, InitializeResult, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use serde_json::{Value, json as json_value};
use wayai_core::{
    AppId, Command, CommandError, GoldenName, InputAction, KeyCombo, LaunchSpec, MouseButton,
    RecordingName, Region, Resolution, RuntimeResolution, Scale, ScreenPoint, SessionError,
    TouchGesture, request, visual_diff,
};
use wayai_record::{RecordError, ToolCallRecord};
use wayai_sessions::SessionRegistry;

use crate::assertion::{self, Expectation, Verdict};
use crate::capture_plan::CapturePlan;
use crate::golden::Golden;
use crate::golden_store::{self, GoldenStore};
use crate::image;
use crate::lookup::{Lookup, SourceChoice};
use crate::params::{
    Action, AnnotationsParams, AppIdParams, AssertScreenParams, ButtonParam, ClickParams,
    ClickTextParams, DragParams, FindTextParams, FrameStatsParams, KeyParams, LaunchParams,
    LogsParams, PinchParams, PointParams, RecordingParams, ReplayParams, ReplyAnnotationParams,
    SaveGoldenParams, ScreenshotParams, ScrollParams, SetResolutionParams, SourceParam,
    SwipeParams, TypeTextParams, WaitForChangeParams, WaitParams, WaitUntilSettledParams,
};
use crate::replay::{self, ReplayOptions, ReplayReport};
use crate::session_backing::SessionBacking;
use crate::session_request;
use crate::shared::Shared;
use crate::text_choice;
use crate::text_finder::TextFinder;
use crate::tool_result::{ToolResult, failure, json, text};
use crate::views;
use crate::wait::{self, SettleOutcome, WaitOutcome};

/// Default number of log lines per stream.
const DEFAULT_LOG_LINES: usize = 200;
/// Longest any wait tool may block.
const MAX_WAIT_MS: u64 = 60_000;
const DEFAULT_CHANGE_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_MIN_CHANGED_PIXELS: usize = 50;
const DEFAULT_QUIET_MS: u64 = 300;
const MAX_QUIET_MS: u64 = 10_000;
const DEFAULT_SETTLE_TIMEOUT_MS: u64 = 10_000;
/// Default per-channel tolerance for visual assertions.
const DEFAULT_TOLERANCE: u8 = 8;
const DEFAULT_SWIPE_MS: u64 = 300;
const DEFAULT_PINCH_MS: u64 = 400;
const DEFAULT_CHECKPOINT_TIMEOUT_MS: u64 = 5_000;
/// Default safety cap for MCP recordings (2 minutes), in case the agent forgets to stop.
const DEFAULT_RECORDING_MAX_SECS: u64 = 120;
/// Hard ceiling for `max_duration_secs` on `start_recording` (1 hour).
const MAX_RECORDING_SECS: u64 = 3_600;
/// Tools left out of recordings: recording control, and replays (their steps would be
/// replayed twice).
const UNRECORDED: [&str; 4] = [
    "start_recording",
    "stop_recording",
    "list_recordings",
    "replay",
];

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
guessing a delay. If an app crashes or misbehaves, read its logs. Launching \
another app puts it on top; when the top app exits, the one below is shown again.

A person may watch in the viewer and draw annotations for you. When a tool result says \
annotations are waiting, call `annotations` to read them; screenshots show unread markup in \
red unless you pass annotations: false. Answer with `reply_annotation`: the person sees your \
message in the viewer; resolve the batch once you have dealt with it.

A person can also take the controls in the viewer (Drive). While they have them, your input \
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

    #[tool(
        description = "Screenshot of the visible app, as PNG. Full size by default, where image \
                       pixels equal input coordinates. Includes the agent cursor once the \
                       pointer has been used."
    )]
    async fn screenshot(&self, Parameters(params): Parameters<ScreenshotParams>) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let scale = match params.scale.map(Scale::new).transpose() {
            Ok(scale) => scale.unwrap_or(Scale::FULL),
            Err(err) => return failure(err),
        };
        let region = match params.region.map(|r| region(r.x, r.y, r.width, r.height)) {
            Some(Ok(region)) => Some(region),
            Some(Err(err)) => return failure(err),
            None => None,
        };
        let shot = match request(shared.sink.as_ref(), Command::Screenshot).await {
            Ok(shot) => shot,
            Err(err) => return failure(err),
        };
        let markup = if params.annotations.unwrap_or(true) {
            shared.annotations.unread_markup()
        } else {
            Vec::new()
        };
        let shot = shot.annotated(&markup);
        let shot = match region.map(|region| shot.crop(region)).transpose() {
            Ok(cropped) => cropped.unwrap_or(shot),
            Err(err) => return failure(err),
        };
        let shot = shot.downscale(scale);
        let png = image::png_base64(&shot)
            .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
        let mut note = screenshot_note(shot.resolution(), scale, region);
        if !markup.is_empty() {
            note.push_str(" The user's unread annotations are drawn on it in red.");
        }
        Ok(CallToolResult::success(vec![
            ContentBlock::image(png, "image/png"),
            ContentBlock::text(note),
        ]))
    }

    #[tool(description = "Click at a point, in output pixels.")]
    async fn click(&self, Parameters(action): Parameters<Action<ClickParams>>) -> ToolResult {
        let params = action.params;
        let at = ScreenPoint::new(params.x, params.y);
        let button = mouse_button(params.button);
        let done = format!("Clicked {} at {at}.", button_name(params.button));
        self.input(
            InputAction::Click { at, button },
            done,
            action.screenshot_ms,
        )
        .await
    }

    #[tool(description = "Double-click at a point, in output pixels.")]
    async fn double_click(
        &self,
        Parameters(action): Parameters<Action<ClickParams>>,
    ) -> ToolResult {
        let params = action.params;
        let at = ScreenPoint::new(params.x, params.y);
        let button = mouse_button(params.button);
        let done = format!("Double-clicked {} at {at}.", button_name(params.button));
        self.input(
            InputAction::DoubleClick { at, button },
            done,
            action.screenshot_ms,
        )
        .await
    }

    #[tool(description = "Press a button at one point, move to another in steps, release.")]
    async fn drag(&self, Parameters(action): Parameters<Action<DragParams>>) -> ToolResult {
        let params = action.params;
        let from = ScreenPoint::new(params.from_x, params.from_y);
        let to = ScreenPoint::new(params.to_x, params.to_y);
        let button = mouse_button(params.button);
        let done = format!("Dragged from {from} to {to}.");
        self.input(
            InputAction::Drag { from, to, button },
            done,
            action.screenshot_ms,
        )
        .await
    }

    #[tool(
        description = "Find UI elements by their text, e.g. a button or menu label: in the \
                       visible app's accessibility tree (exact names and roles) when it has \
                       one, else by OCR of the screen. Returns each match's box and center, \
                       best first. Use it to locate things without guessing pixels."
    )]
    async fn find_text(&self, Parameters(params): Parameters<FindTextParams>) -> ToolResult {
        let lookup = match self
            .lookup(&params.text, params.role.as_deref(), params.source)
            .await
        {
            Ok(lookup) => lookup,
            Err(err) => return failure(err),
        };
        let matches: Vec<views::FoundView> = lookup
            .found
            .iter()
            .enumerate()
            .map(|(i, found)| views::found_view(i + 1, found))
            .collect();
        json(&json_value!({
            "source": lookup.source.map(views::source_name),
            "matches": matches,
            "notes": lookup.notes,
        }))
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
        let params = action.params;
        let lookup = match self
            .lookup(&params.text, params.role.as_deref(), params.source)
            .await
        {
            Ok(lookup) => lookup,
            Err(err) => return failure(err),
        };
        let chosen = match text_choice::choose(&lookup.found, params.index, &params.text) {
            Ok(chosen) => &lookup.found[chosen],
            Err(err) => return failure(with_notes(err, &lookup)),
        };
        let at = views::center(chosen.element.region);
        let button = mouse_button(params.button);
        let done = format!("Clicked {} at {at}.", views::describe(&chosen.element));
        self.input(
            InputAction::Click { at, button },
            done,
            action.screenshot_ms,
        )
        .await
    }

    /// Looks `text` up and keeps the matches with `role`, if given.
    async fn lookup(
        &self,
        text: &str,
        role: Option<&str>,
        source: SourceParam,
    ) -> Result<Lookup, String> {
        if text.trim().is_empty() {
            return Err("text is empty; give the label to look for".to_owned());
        }
        let shared = self.active()?;
        let choice = match source {
            SourceParam::Auto => SourceChoice::Auto,
            SourceParam::Accessibility => SourceChoice::Accessibility,
            SourceParam::Ocr => SourceChoice::Ocr,
        };
        let mut lookup = shared
            .finder
            .find(shared.sink.as_ref(), text, choice)
            .await?;
        if let Some(role) = role {
            let role = role.trim();
            lookup.found.retain(|found| {
                found
                    .element
                    .role
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(role))
            });
        }
        Ok(lookup)
    }

    #[tool(
        description = "Tap the touchscreen with one finger. For touch-first apps such as the \
                       Android emulator; desktop apps usually want click."
    )]
    async fn tap(&self, Parameters(action): Parameters<Action<PointParams>>) -> ToolResult {
        let params = action.params;
        let at = ScreenPoint::new(params.x, params.y);
        let gesture = TouchGesture::tap(at);
        self.input(
            InputAction::Touch(gesture),
            format!("Tapped at {at}."),
            action.screenshot_ms,
        )
        .await
    }

    #[tool(
        description = "Slide one finger across the touchscreen, e.g. to scroll a list, \
                       swipe between pages or open a drawer. Short durations fling."
    )]
    async fn swipe(&self, Parameters(action): Parameters<Action<SwipeParams>>) -> ToolResult {
        let params = action.params;
        let from = ScreenPoint::new(params.from_x, params.from_y);
        let to = ScreenPoint::new(params.to_x, params.to_y);
        let duration = Duration::from_millis(params.duration_ms.unwrap_or(DEFAULT_SWIPE_MS));
        match TouchGesture::swipe(from, to, duration) {
            Ok(gesture) => {
                let done = format!("Swiped from {from} to {to} in {} ms.", duration.as_millis());
                self.input(InputAction::Touch(gesture), done, action.screenshot_ms)
                    .await
            }
            Err(err) => failure(err),
        }
    }

    #[tool(
        description = "Pinch with two fingers on a horizontal line through a center point: \
                       spreading them (to_distance > from_distance) zooms in, closing them \
                       zooms out."
    )]
    async fn pinch(&self, Parameters(action): Parameters<Action<PinchParams>>) -> ToolResult {
        let params = action.params;
        let center = ScreenPoint::new(params.x, params.y);
        let duration = Duration::from_millis(params.duration_ms.unwrap_or(DEFAULT_PINCH_MS));
        let gesture =
            TouchGesture::pinch(center, params.from_distance, params.to_distance, duration);
        match gesture {
            Ok(gesture) => {
                let done = format!(
                    "Pinched at {center} from {} to {} pixels apart.",
                    params.from_distance, params.to_distance
                );
                self.input(InputAction::Touch(gesture), done, action.screenshot_ms)
                    .await
            }
            Err(err) => failure(err),
        }
    }

    #[tool(description = "Scroll with the mouse wheel at a point. dy > 0 scrolls down.")]
    async fn scroll(&self, Parameters(action): Parameters<Action<ScrollParams>>) -> ToolResult {
        let params = action.params;
        let at = ScreenPoint::new(params.x, params.y);
        let (dx, dy) = (params.dx, params.dy);
        let done = format!("Scrolled dx={dx} dy={dy} at {at}.");
        self.input(
            InputAction::Scroll { at, dx, dy },
            done,
            action.screenshot_ms,
        )
        .await
    }

    #[tool(
        name = "move",
        description = "Move the pointer to a point without clicking (hover)."
    )]
    async fn move_pointer(
        &self,
        Parameters(action): Parameters<Action<PointParams>>,
    ) -> ToolResult {
        let params = action.params;
        let to = ScreenPoint::new(params.x, params.y);
        self.input(
            InputAction::Move { to },
            format!("Moved to {to}."),
            action.screenshot_ms,
        )
        .await
    }

    #[tool(description = "Type text into the visible app, as key presses.")]
    async fn type_text(
        &self,
        Parameters(action): Parameters<Action<TypeTextParams>>,
    ) -> ToolResult {
        let params = action.params;
        let done = format!("Typed {} characters.", params.text.chars().count());
        self.input(
            InputAction::TypeText { text: params.text },
            done,
            action.screenshot_ms,
        )
        .await
    }

    #[tool(description = "Press a key or key combo, e.g. \"Return\" or \"ctrl+s\".")]
    async fn key(&self, Parameters(action): Parameters<Action<KeyParams>>) -> ToolResult {
        let params = action.params;
        let combo: KeyCombo = match params.key.parse() {
            Ok(combo) => combo,
            Err(err) => return failure(err),
        };
        let done = format!("Pressed {combo}.");
        self.input(InputAction::Key { combo }, done, action.screenshot_ms)
            .await
    }

    #[tool(
        description = "Start an app. It goes on top of any running apps and is shown as soon as \
                       it opens a window. Returns its id for logs, kill and restart."
    )]
    async fn launch(&self, Parameters(action): Parameters<Action<LaunchParams>>) -> ToolResult {
        let params = action.params;
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let resolution = match params
            .resolution
            .map(|r| r.parse::<Resolution>())
            .transpose()
        {
            Ok(resolution) => resolution,
            Err(err) => return failure(err),
        };
        let spec = LaunchSpec {
            command: params.command,
            args: params.args,
            env: params.env.into_iter().collect(),
            cwd: params.cwd.map(PathBuf::from),
            resolution,
            background: params.background,
        };
        let info = request(shared.sink.as_ref(), |reply| Command::Launch(spec, reply)).await;
        action.screenshot_ms.finish(&shared, app_result(info)).await
    }

    #[tool(
        description = "Running apps, oldest first. Exited apps drop off this list, but their \
                       logs and exit status stay readable by id (for the 16 most recent exits)."
    )]
    async fn list_apps(&self) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        match request(shared.sink.as_ref(), Command::ListApps).await {
            Ok(apps) => json(&apps.iter().map(views::app_view).collect::<Vec<_>>()),
            Err(err) => failure(err),
        }
    }

    #[tool(
        description = "The end of an app's stdout and stderr, and its exit status. Kept after \
                       the app exits, so crash output can still be read."
    )]
    async fn logs(&self, Parameters(params): Parameters<LogsParams>) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let id = AppId::new(params.id);
        let lines = params.lines.unwrap_or(DEFAULT_LOG_LINES);
        let logs = request(shared.sink.as_ref(), |reply| Command::Logs {
            id,
            lines: Some(lines),
            reply,
        })
        .await;
        match logs {
            Ok(logs) => text(views::logs_text(&logs, lines)),
            Err(err) => failure(err),
        }
    }

    #[tool(
        description = "Bring a running app to the front, making it the visible app. Use it for \
                       apps launched in the background or covered by a later launch."
    )]
    async fn switch_to(&self, Parameters(action): Parameters<Action<AppIdParams>>) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let id = AppId::new(action.params.id);
        let info = request(shared.sink.as_ref(), |reply| Command::SwitchTo(id, reply)).await;
        action.screenshot_ms.finish(&shared, app_result(info)).await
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
        let params = action.params;
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let resolution = match params.resolution.parse::<RuntimeResolution>() {
            Ok(resolution) => resolution,
            Err(err) => return failure(err),
        };
        let app = params.app.map(AppId::new);
        let result = app_result(
            request(shared.sink.as_ref(), |reply| Command::SetResolution {
                app,
                resolution,
                reply,
            })
            .await,
        );
        action.screenshot_ms.finish(&shared, result).await
    }

    #[tool(description = "Stop an app and its child processes. Waits until it has exited.")]
    async fn kill(&self, Parameters(action): Parameters<Action<AppIdParams>>) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let id = AppId::new(action.params.id);
        let info = request(shared.sink.as_ref(), |reply| Command::Kill(id, reply)).await;
        action.screenshot_ms.finish(&shared, app_result(info)).await
    }

    #[tool(
        description = "Stop an app if it is running and start it again with the same command. \
                       Keeps the same id; logs start fresh."
    )]
    async fn restart(&self, Parameters(action): Parameters<Action<AppIdParams>>) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let id = AppId::new(action.params.id);
        let info = request(shared.sink.as_ref(), |reply| Command::Restart(id, reply)).await;
        action.screenshot_ms.finish(&shared, app_result(info)).await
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
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let quiet_ms = params.quiet_ms.unwrap_or(DEFAULT_QUIET_MS);
        let timeout_ms = params.timeout_ms.unwrap_or(DEFAULT_SETTLE_TIMEOUT_MS);
        if quiet_ms > MAX_QUIET_MS || timeout_ms > MAX_WAIT_MS {
            return failure(format!(
                "quiet_ms can be at most {MAX_QUIET_MS} and timeout_ms at most {MAX_WAIT_MS}"
            ));
        }
        let min_pixels = params
            .min_changed_pixels
            .unwrap_or(DEFAULT_MIN_CHANGED_PIXELS as u64)
            .max(1);
        let quiet = Duration::from_millis(quiet_ms);
        let timeout = Duration::from_millis(timeout_ms);
        match wait::until_settled(shared.sink.as_ref(), quiet, min_pixels, timeout).await {
            Ok(SettleOutcome::Settled { waited }) => text(format!(
                "Settled: nothing changed for {quiet_ms} ms (waited {} ms).",
                waited.as_millis()
            )),
            Ok(SettleOutcome::TimedOut) => text(still_changing(&shared, timeout_ms).await),
            Err(err) => failure(err),
        }
    }

    #[tool(
        description = "How an app has been drawing: frame rate and frames over the last few \
                       seconds, jank (frames much later than usual) and the longest stall, \
                       time from launch to first frame, and time since its last frame. \
                       Defaults to the visible app."
    )]
    async fn frame_stats(&self, Parameters(params): Parameters<FrameStatsParams>) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let app = params.id.map(AppId::new);
        match request(shared.sink.as_ref(), |reply| {
            Command::FrameStats(app, reply)
        })
        .await
        {
            Ok(stats) => json(&views::frame_stats_view(&stats)),
            Err(err) => failure(err),
        }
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
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let timeout_ms = params.timeout_ms.unwrap_or(DEFAULT_CHANGE_TIMEOUT_MS);
        if timeout_ms > MAX_WAIT_MS {
            return failure(format!("timeout_ms can be at most {MAX_WAIT_MS}"));
        }
        let region = match params.region.map(|r| region(r.x, r.y, r.width, r.height)) {
            Some(Ok(region)) => Some(region),
            Some(Err(err)) => return failure(err),
            None => None,
        };
        let threshold = params
            .min_changed_pixels
            .unwrap_or(DEFAULT_MIN_CHANGED_PIXELS)
            .max(1);
        let timeout = Duration::from_millis(timeout_ms);
        match wait::for_change(shared.sink.as_ref(), region, threshold, timeout).await {
            Ok(WaitOutcome::Changed { after, pixels }) => text(format!(
                "Screen changed after {} ms ({pixels} pixels differ).",
                after.as_millis()
            )),
            Ok(WaitOutcome::Resized { after, from, to }) => text(format!(
                "Screen changed size from {from} to {to} after {} ms.",
                after.as_millis()
            )),
            Ok(WaitOutcome::TimedOut { most }) => text(format!(
                "No change within {timeout_ms} ms (at most {most} pixels differed; the \
                 threshold is {threshold})."
            )),
            Err(err) => failure(err),
        }
    }

    #[tool(
        description = "Annotations the user drew in the viewer and sent to you: boxes, \
                       arrows, pen strokes, highlights and comments, each batch with the \
                       frame it was drawn on (markup in red). By default returns only unread \
                       batches and marks them read."
    )]
    async fn annotations(&self, Parameters(params): Parameters<AnnotationsParams>) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let batches = match params.history {
            Some(count) => shared.annotations.recent(count),
            None => shared.annotations.take_unread(),
        };
        if batches.is_empty() {
            return text("No unread annotations.");
        }
        let mut content = Vec::new();
        for stored in &batches {
            let view = serde_json::to_string_pretty(&views::batch_view(stored))
                .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
            let batch = &stored.batch;
            let frame = batch.frame.annotated(&batch.annotations);
            let png = image::png_base64(&frame)
                .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
            content.push(ContentBlock::text(view));
            content.push(ContentBlock::image(png, "image/png"));
        }
        Ok(CallToolResult::success(content))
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
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let resolve = params.resolve.unwrap_or(false);
        let replied = params.message.is_some();
        let id = params.id;
        if let Err(err) = shared.annotations.reply(id, params.message, resolve) {
            return failure(err);
        }
        let done = match (replied, resolve) {
            (true, true) => format!("Replied to batch #{id} and marked it resolved."),
            (true, false) => format!("Replied to batch #{id}."),
            _ => format!("Marked batch #{id} resolved."),
        };
        text(format!("{done} The user sees it in the viewer."))
    }

    #[tool(
        description = "Save the screen (or a region of it) as a golden screenshot, to check \
                       later with assert_screen, e.g. after a change or in another session. \
                       The agent cursor is left out. Goldens are files that persist."
    )]
    async fn save_golden(&self, Parameters(params): Parameters<SaveGoldenParams>) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let name = match GoldenName::new(&params.name) {
            Ok(name) => name,
            Err(err) => return failure(err),
        };
        let region = match params.region.map(|r| region(r.x, r.y, r.width, r.height)) {
            Some(Ok(region)) => Some(region),
            Some(Err(err)) => return failure(err),
            None => None,
        };
        let screen = match request(shared.sink.as_ref(), Command::CleanScreenshot).await {
            Ok(screen) => screen,
            Err(err) => return failure(err),
        };
        let image = match region.map(|region| screen.crop(region)) {
            Some(Ok(cropped)) => cropped,
            Some(Err(err)) => return failure(err),
            None => screen.clone(),
        };
        let golden = Golden {
            name,
            image,
            screen: screen.resolution(),
            region,
            saved_at: SystemTime::now(),
        };
        let replaced = match shared.goldens.save(&golden) {
            Ok(replaced) => replaced,
            Err(err) => return failure(err),
        };
        let png = image::png_base64(&golden.image)
            .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
        let what = golden
            .region
            .map_or_else(|| "the whole screen".to_owned(), |r| format!("region {r}"));
        let verb = if replaced { "Replaced" } else { "Saved" };
        Ok(CallToolResult::success(vec![
            ContentBlock::text(format!(
                "{verb} golden {:?}: {what} of the {} screen. This is what it holds.",
                golden.name.as_str(),
                golden.screen
            )),
            ContentBlock::image(png, "image/png"),
        ]))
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
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let timeout_ms = params.timeout_ms.unwrap_or(0);
        if timeout_ms > MAX_WAIT_MS {
            return failure(format!("timeout_ms can be at most {MAX_WAIT_MS}"));
        }
        let golden = match GoldenName::new(&params.name)
            .map_err(|err| err.to_string())
            .and_then(|name| shared.goldens.load(&name).map_err(|err| err.to_string()))
        {
            Ok(golden) => golden,
            Err(err) => return failure(err),
        };
        let ignore: Result<Vec<Region>, String> = params
            .ignore
            .unwrap_or_default()
            .iter()
            .map(|r| region(r.x, r.y, r.width, r.height))
            .collect();
        let ignore = match ignore {
            Ok(ignore) => ignore,
            Err(err) => return failure(err),
        };
        let expectation = Expectation {
            golden: &golden,
            tolerance: params.tolerance.unwrap_or(DEFAULT_TOLERANCE),
            max_differing: params.max_differing_pixels.unwrap_or(0),
            ignore: &ignore,
            timeout: Duration::from_millis(timeout_ms),
        };
        match assertion::check(shared.sink.as_ref(), &expectation).await {
            Ok(verdict) => verdict_result(&expectation, verdict),
            Err(err) => failure(err),
        }
    }

    #[tool(description = "The golden screenshots saved with save_golden, and where they are kept.")]
    async fn list_goldens(&self) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let goldens = match shared.goldens.list() {
            Ok(goldens) => goldens,
            Err(err) => return failure(err),
        };
        let dir = shared.goldens.dir().display().to_string();
        if goldens.is_empty() {
            return text(format!(
                "No goldens in {dir} yet; save one with save_golden."
            ));
        }
        let listed: Vec<Value> = goldens
            .iter()
            .map(|golden| {
                json_value!({
                    "name": golden.name.as_str(),
                    "screen": golden.screen.to_string(),
                    "region": golden.region.map(|r| r.to_string()),
                    "saved_secs_ago": golden_store::age_secs(golden.saved_at),
                })
            })
            .collect();
        json(&json_value!({ "dir": dir, "goldens": listed }))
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
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let max_secs = params
            .max_duration_secs
            .unwrap_or(DEFAULT_RECORDING_MAX_SECS);
        if max_secs == 0 || max_secs > MAX_RECORDING_SECS {
            return failure(format!(
                "max_duration_secs must be between 1 and {MAX_RECORDING_SECS}"
            ));
        }
        let name = match RecordingName::new(&params.name) {
            Ok(name) => name,
            Err(err) => return failure(err),
        };
        let screen = match request(shared.sink.as_ref(), Command::CleanScreenshot).await {
            Ok(screen) => screen.resolution(),
            Err(err) => return failure(err),
        };
        let apps = match request(shared.sink.as_ref(), Command::ListApps).await {
            Ok(apps) => apps.into_iter().map(|app| app.command).collect(),
            Err(err) => return failure(err),
        };
        match shared.recorder.start(
            name.clone(),
            Arc::clone(&shared.sink),
            screen,
            apps,
            Some(Duration::from_secs(max_secs)),
        ) {
            Ok(dir) => text(format!(
                "Recording {:?} into {} (auto-stops after {max_secs} s). Stop it with \
                 stop_recording.",
                name.as_str(),
                dir.display()
            )),
            Err(err) => failure(err),
        }
    }

    #[tool(description = "Stop the recording started with start_recording.")]
    async fn stop_recording(&self) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        match shared.recorder.stop() {
            Ok(summary) => text(format!(
                "Stopped recording {:?}: {}, {} frames, {} timeline events. Watch it in \
                 the viewer at /view/recordings/{}, or replay it with replay.",
                summary.name,
                seconds(summary.duration_ms.unwrap_or(0)),
                summary.frames,
                summary.events,
                summary.name
            )),
            Err(RecordError::NotRecording) => stop_recording_idle(&shared.recorder),
            Err(err) => failure(err),
        }
    }

    #[tool(description = "The saved recordings, and the one in progress if any.")]
    async fn list_recordings(&self) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        match wayai_record::list(shared.recorder.root()) {
            Ok(recordings) => json(&json_value!({
                "dir": shared.recorder.root().display().to_string(),
                "recording_now": shared.recorder.active().map(|name| name.to_string()),
                "recordings": recordings,
            })),
            Err(err) => failure(err),
        }
    }

    #[tool(
        description = "Replay a recording as a regression test: run its actions again \
                       (launches, clicks, typing, keys, app switching), waiting for the screen \
                       to settle between them, and compare every screenshot taken while \
                       recording with the screen now. Reports the checks that failed, with \
                       an image of the first difference. Starts from an empty screen."
    )]
    async fn replay(&self, Parameters(params): Parameters<ReplayParams>) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        let timeout_ms = params
            .checkpoint_timeout_ms
            .unwrap_or(DEFAULT_CHECKPOINT_TIMEOUT_MS);
        if timeout_ms > MAX_WAIT_MS {
            return failure(format!(
                "checkpoint_timeout_ms can be at most {MAX_WAIT_MS}"
            ));
        }
        let name = match RecordingName::new(&params.name) {
            Ok(name) => name,
            Err(err) => return failure(err),
        };
        if shared.recorder.active().as_ref() == Some(&name) {
            return failure("that recording is still running; stop_recording first");
        }
        let timeline = match wayai_record::load(shared.recorder.root(), &name) {
            Ok(timeline) => timeline,
            Err(err) => return failure(err),
        };
        if let Err(err) = clear_screen(&shared, params.kill_running.unwrap_or(false)).await {
            return failure(err);
        }
        let options = ReplayOptions {
            checkpoint_timeout: Duration::from_millis(timeout_ms),
            tolerance: params.tolerance.unwrap_or(DEFAULT_TOLERANCE),
        };
        let root = shared.recorder.root();
        let report =
            replay::run(self, shared.sink.as_ref(), root, &name, &timeline, &options).await;
        Ok(report_result(&name, &report))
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

    async fn input(&self, action: InputAction, done: String, capture: CapturePlan) -> ToolResult {
        let shared = match self.active() {
            Ok(shared) => shared,
            Err(err) => return failure(err),
        };
        if shared.drive.is_driven() {
            return failure(CommandError::PersonHasControls);
        }
        match request(shared.sink.as_ref(), |reply| Command::Input(action, reply)).await {
            Ok(()) => capture.finish(&shared, text(done)).await,
            Err(err) => failure(err),
        }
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
        let tool = request.name.to_string();
        let args = request.arguments.clone().map_or(Value::Null, Value::Object);
        let called_at = std::time::Instant::now();
        let context = ToolCallContext::new(self, request, context);
        let mut response = self.tool_router.call(context).await?;
        let Ok(shared) = self.active() else {
            return Ok(response);
        };
        if let CallToolResponse::Complete(result) = &response {
            record_call(&shared, &tool, args, called_at, result).await;
        }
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

/// Makes sure no app is running before a replay: kills them if `kill`, else refuses.
async fn clear_screen(shared: &Shared, kill: bool) -> Result<(), String> {
    let apps = request(shared.sink.as_ref(), Command::ListApps)
        .await
        .map_err(|err| err.to_string())?;
    if apps.is_empty() {
        return Ok(());
    }
    if !kill {
        let running: Vec<String> = apps
            .iter()
            .map(|app| format!("{} ({})", app.id, app.command))
            .collect();
        return Err(format!(
            "apps are running: {}. A replay starts from an empty screen; kill them, or \
             pass kill_running: true.",
            running.join(", ")
        ));
    }
    for app in apps {
        request(shared.sink.as_ref(), |reply| Command::Kill(app.id, reply))
            .await
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

/// Logs a finished tool call to the recording in progress; a screenshot also gets a
/// cursor-free checkpoint for replays.
async fn record_call(
    shared: &Shared,
    tool: &str,
    args: Value,
    called_at: std::time::Instant,
    result: &CallToolResult,
) {
    if shared.recorder.active().is_none() || UNRECORDED.contains(&tool) {
        return;
    }
    let checkpoint = if tool == "screenshot" && result.is_error != Some(true) {
        checkpoint(shared).await
    } else {
        None
    };
    let output: Vec<&str> = result
        .content
        .iter()
        .filter_map(|block| block.as_text())
        .map(|text| text.text.as_str())
        .collect();
    shared.recorder.log_tool_call(ToolCallRecord {
        tool: tool.to_owned(),
        args,
        ok: result.is_error != Some(true),
        result: output.join("\n"),
        called_at,
        duration: called_at.elapsed(),
        checkpoint,
    });
}

async fn checkpoint(shared: &Shared) -> Option<String> {
    let screen = request(shared.sink.as_ref(), Command::CleanScreenshot)
        .await
        .ok()?;
    let png = image::encode_png(&screen).ok()?;
    shared.recorder.save_checkpoint(&png)
}

/// Why the screen did not settle, for the agent.
async fn still_changing(shared: &Shared, timeout_ms: u64) -> String {
    let stats = request(shared.sink.as_ref(), |reply| {
        Command::FrameStats(None, reply)
    })
    .await;
    let rate = match stats {
        Ok(stats) => format!(" The visible app is drawing at {:.1} frames/s.", stats.fps),
        Err(_) => String::new(),
    };
    format!(
        "Still changing after {timeout_ms} ms.{rate} It may be animating; take a \
         screenshot, or raise min_changed_pixels to ignore small animations."
    )
}

fn session_error(err: &SessionError) -> ErrorData {
    match err {
        SessionError::InvalidName(_) => ErrorData::invalid_params(err.to_string(), None),
        _ => ErrorData::internal_error(err.to_string(), None),
    }
}

fn stop_recording_idle(recorder: &wayai_record::Recorder) -> ToolResult {
    let Some(auto) = recorder.take_auto_stopped() else {
        return failure(RecordError::NotRecording);
    };
    let s = auto.summary;
    text(format!(
        "Recording {:?} already stopped automatically after reaching its {} s limit \
         ({}, {} frames, {} timeline events). Watch it in the viewer at \
         /view/recordings/{}, or replay it with replay.",
        s.name,
        auto.limit.as_secs(),
        seconds(s.duration_ms.unwrap_or(0)),
        s.frames,
        s.events,
        s.name
    ))
}

/// `message`, followed by how the lookup went when that explains it.
fn with_notes(message: String, lookup: &Lookup) -> String {
    if lookup.notes.is_empty() {
        return message;
    }
    format!("{message} ({})", lookup.notes.join("; "))
}

/// `ms` as seconds with one decimal, e.g. "12.3 s".
fn seconds(ms: u64) -> String {
    format!("{}.{} s", ms / 1000, ms % 1000 / 100)
}

/// The tool result for a replay: success if every check passed, else a tool error listing
/// the failures with an image of the first one that has a picture.
fn report_result(name: &RecordingName, report: &ReplayReport) -> CallToolResult {
    let mut summary = format!(
        "Replayed {:?}: {} actions run, {} checks, {} failed, {} recorded calls skipped.",
        name.as_str(),
        report.actions,
        report.checks,
        report.failures.len(),
        report.skipped
    );
    for note in &report.notes {
        let _ = write!(summary, "\nNote: {note}");
    }
    for failure in &report.failures {
        let _ = write!(
            summary,
            "\nStep {} ({} at {}): {}",
            failure.step,
            failure.tool,
            seconds(failure.t_ms),
            failure.message
        );
    }
    if report.failures.is_empty() {
        return CallToolResult::success(vec![ContentBlock::text(summary)]);
    }
    let mut content = vec![ContentBlock::text(summary)];
    if let Some(image) = report
        .failures
        .iter()
        .find_map(|failure| failure.image.clone())
    {
        content.push(ContentBlock::image(image, "image/png"));
    }
    CallToolResult::error(content)
}

/// The tool result for a visual assertion: success on a match, a tool error with the diff
/// image otherwise.
fn verdict_result(expected: &Expectation<'_>, verdict: Verdict) -> ToolResult {
    let golden = expected.golden;
    let name = golden.name.as_str();
    let limits = format!(
        "allowed {}, tolerance {}",
        expected.max_differing, expected.tolerance
    );
    match verdict {
        Verdict::Match { diff } => text(format!(
            "Matches golden {name:?}: {} of {} compared pixels differ ({limits}).",
            diff.differing, diff.compared
        )),
        Verdict::WrongScreen { actual } => failure(format!(
            "The screen is {actual} but golden {name:?} was saved on a {} screen; switch \
             to the app it was taken from, or save the golden again.",
            golden.screen
        )),
        Verdict::Mismatch { diff, current } => {
            let place = diff.bounds.map_or_else(String::new, |bounds| {
                format!(
                    ", all within {}",
                    assertion::on_screen(golden.region, bounds)
                )
            });
            let picture = visual_diff::diff_image(&golden.image, &current, &diff);
            let png = image::png_base64(&picture)
                .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
            Ok(CallToolResult::error(vec![
                ContentBlock::text(format!(
                    "Does not match golden {name:?}: {} of {} compared pixels differ \
                     ({limits}){place} (screen coordinates). The image shows golden | \
                     current | differences in red. If the change is intended, save_golden \
                     again.",
                    diff.differing, diff.compared
                )),
                ContentBlock::image(png, "image/png"),
            ]))
        }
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

fn app_result(info: Result<wayai_core::AppInfo, CommandError>) -> ToolResult {
    match info {
        Ok(info) => json(&views::app_view(&info)),
        Err(err) => failure(err),
    }
}

fn region(x: u32, y: u32, width: u32, height: u32) -> Result<Region, String> {
    let size = Resolution::new(width, height).map_err(|err| format!("region size: {err}"))?;
    Ok(Region::new(ScreenPoint::new(x, y), size))
}

/// Tells the agent how image pixels map back to input coordinates.
fn screenshot_note(size: Resolution, scale: Scale, region: Option<Region>) -> String {
    let mut note = format!("{size} screenshot.");
    if let Some(region) = region {
        let origin = region.origin();
        let _ = write!(
            note,
            " Cropped to {region}: add ({}, {}) to image coordinates.",
            origin.x(),
            origin.y()
        );
    }
    if scale != Scale::FULL {
        let factor = scale.get();
        let _ = write!(
            note,
            " Scaled by {factor}: divide image coordinates by {factor} before clicking."
        );
    }
    if region.is_none() && scale == Scale::FULL {
        note.push_str(" Image pixels are input coordinates.");
    }
    note
}

fn mouse_button(button: ButtonParam) -> MouseButton {
    match button {
        ButtonParam::Left => MouseButton::Left,
        ButtonParam::Right => MouseButton::Right,
        ButtonParam::Middle => MouseButton::Middle,
    }
}

fn button_name(button: ButtonParam) -> &'static str {
    match button {
        ButtonParam::Left => "left",
        ButtonParam::Right => "right",
        ButtonParam::Middle => "middle",
    }
}

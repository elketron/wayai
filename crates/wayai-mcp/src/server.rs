use std::fmt::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolRequestParams, CallToolResponse};
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use wayai_core::{
    AnnotationStore, AppId, Command, CommandError, CommandSink, InputAction, KeyCombo, LaunchSpec,
    MouseButton, Region, Resolution, Scale, ScreenPoint, request,
};

use crate::image;
use crate::params::{
    AnnotationsParams, AppIdParams, ButtonParam, ClickParams, DragParams, FrameStatsParams,
    KeyParams, LaunchParams, LogsParams, PointParams, ReplyAnnotationParams, ScreenshotParams,
    ScrollParams, TypeTextParams, WaitForChangeParams, WaitParams, WaitUntilSettledParams,
};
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

const INSTRUCTIONS: &str = "\
wayai is a Wayland compositor you operate. It shows exactly one app at a time, filling the \
whole screen, so there is no overlap, focus or window placement to reason about.

Coordinates: a pixel in a full-size screenshot is the point to click. All pointer tools take \
output pixels, origin top-left.

Typical loop: launch an app, take a screenshot, act with click/type_text/key, take another \
screenshot to check the result. Launching another app puts it on top (or behind, with \
background); switch_to brings an app back to the front. When an effect takes time (an app starting, a page \
loading), use wait_until_settled (or wait_for_change) before the screenshot instead of \
guessing a delay. If an app crashes or misbehaves, read its logs. Launching \
another app puts it on top; when the top app exits, the one below is shown again.

A person may watch in the viewer and draw annotations for you. When a tool result says \
annotations are waiting, call `annotations` to read them; screenshots show unread markup in \
red unless you pass annotations: false. Answer with `reply_annotation`: the person sees your \
message in the viewer; resolve the batch once you have dealt with it.

Your pointer and keyboard exist only inside wayai and never touch the host machine.";

/// The MCP tools. One instance per MCP session; all share the compositor.
#[derive(Clone)]
pub struct WayaiServer {
    sink: Arc<dyn CommandSink>,
    annotations: Arc<AnnotationStore>,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl WayaiServer {
    pub fn new(sink: Arc<dyn CommandSink>, annotations: Arc<AnnotationStore>) -> Self {
        Self {
            sink,
            annotations,
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Screenshot of the visible app, as PNG. Full size by default, where image \
                       pixels equal input coordinates. Includes the agent cursor once the \
                       pointer has been used."
    )]
    async fn screenshot(&self, Parameters(params): Parameters<ScreenshotParams>) -> ToolResult {
        let scale = match params.scale.map(Scale::new).transpose() {
            Ok(scale) => scale.unwrap_or(Scale::FULL),
            Err(err) => return failure(err),
        };
        let region = match params.region.map(|r| region(r.x, r.y, r.width, r.height)) {
            Some(Ok(region)) => Some(region),
            Some(Err(err)) => return failure(err),
            None => None,
        };
        let shot = match request(self.sink.as_ref(), Command::Screenshot).await {
            Ok(shot) => shot,
            Err(err) => return failure(err),
        };
        let markup = if params.annotations.unwrap_or(true) {
            self.annotations.unread_markup()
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
    async fn click(&self, Parameters(params): Parameters<ClickParams>) -> ToolResult {
        let at = ScreenPoint::new(params.x, params.y);
        let button = mouse_button(params.button);
        let done = format!("Clicked {} at {at}.", button_name(params.button));
        self.input(InputAction::Click { at, button }, done).await
    }

    #[tool(description = "Double-click at a point, in output pixels.")]
    async fn double_click(&self, Parameters(params): Parameters<ClickParams>) -> ToolResult {
        let at = ScreenPoint::new(params.x, params.y);
        let button = mouse_button(params.button);
        let done = format!("Double-clicked {} at {at}.", button_name(params.button));
        self.input(InputAction::DoubleClick { at, button }, done)
            .await
    }

    #[tool(description = "Press a button at one point, move to another in steps, release.")]
    async fn drag(&self, Parameters(params): Parameters<DragParams>) -> ToolResult {
        let from = ScreenPoint::new(params.from_x, params.from_y);
        let to = ScreenPoint::new(params.to_x, params.to_y);
        let button = mouse_button(params.button);
        let done = format!("Dragged from {from} to {to}.");
        self.input(InputAction::Drag { from, to, button }, done)
            .await
    }

    #[tool(description = "Scroll with the mouse wheel at a point. dy > 0 scrolls down.")]
    async fn scroll(&self, Parameters(params): Parameters<ScrollParams>) -> ToolResult {
        let at = ScreenPoint::new(params.x, params.y);
        let (dx, dy) = (params.dx, params.dy);
        let done = format!("Scrolled dx={dx} dy={dy} at {at}.");
        self.input(InputAction::Scroll { at, dx, dy }, done).await
    }

    #[tool(
        name = "move",
        description = "Move the pointer to a point without clicking (hover)."
    )]
    async fn move_pointer(&self, Parameters(params): Parameters<PointParams>) -> ToolResult {
        let to = ScreenPoint::new(params.x, params.y);
        self.input(InputAction::Move { to }, format!("Moved to {to}."))
            .await
    }

    #[tool(description = "Type text into the visible app, as key presses.")]
    async fn type_text(&self, Parameters(params): Parameters<TypeTextParams>) -> ToolResult {
        let done = format!("Typed {} characters.", params.text.chars().count());
        let action = InputAction::TypeText { text: params.text };
        self.input(action, done).await
    }

    #[tool(description = "Press a key or key combo, e.g. \"Return\" or \"ctrl+s\".")]
    async fn key(&self, Parameters(params): Parameters<KeyParams>) -> ToolResult {
        let combo: KeyCombo = match params.key.parse() {
            Ok(combo) => combo,
            Err(err) => return failure(err),
        };
        let done = format!("Pressed {combo}.");
        self.input(InputAction::Key { combo }, done).await
    }

    #[tool(
        description = "Start an app. It goes on top of any running apps and is shown as soon as \
                       it opens a window. Returns its id for logs, kill and restart."
    )]
    async fn launch(&self, Parameters(params): Parameters<LaunchParams>) -> ToolResult {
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
        let info = request(self.sink.as_ref(), |reply| Command::Launch(spec, reply)).await;
        app_result(info)
    }

    #[tool(
        description = "Running apps, oldest first. Exited apps drop off this list, but their \
                       logs and exit status stay readable by id (for the 16 most recent exits)."
    )]
    async fn list_apps(&self) -> ToolResult {
        match request(self.sink.as_ref(), Command::ListApps).await {
            Ok(apps) => json(&apps.iter().map(views::app_view).collect::<Vec<_>>()),
            Err(err) => failure(err),
        }
    }

    #[tool(
        description = "The end of an app's stdout and stderr, and its exit status. Kept after \
                       the app exits, so crash output can still be read."
    )]
    async fn logs(&self, Parameters(params): Parameters<LogsParams>) -> ToolResult {
        let id = AppId::new(params.id);
        let lines = params.lines.unwrap_or(DEFAULT_LOG_LINES);
        let logs = request(self.sink.as_ref(), |reply| Command::Logs {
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
    async fn switch_to(&self, Parameters(params): Parameters<AppIdParams>) -> ToolResult {
        let id = AppId::new(params.id);
        app_result(request(self.sink.as_ref(), |reply| Command::SwitchTo(id, reply)).await)
    }

    #[tool(description = "Stop an app and its child processes. Waits until it has exited.")]
    async fn kill(&self, Parameters(params): Parameters<AppIdParams>) -> ToolResult {
        let id = AppId::new(params.id);
        app_result(request(self.sink.as_ref(), |reply| Command::Kill(id, reply)).await)
    }

    #[tool(
        description = "Stop an app if it is running and start it again with the same command. \
                       Keeps the same id; logs start fresh."
    )]
    async fn restart(&self, Parameters(params): Parameters<AppIdParams>) -> ToolResult {
        let id = AppId::new(params.id);
        app_result(request(self.sink.as_ref(), |reply| Command::Restart(id, reply)).await)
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
        match wait::until_settled(self.sink.as_ref(), quiet, min_pixels, timeout).await {
            Ok(SettleOutcome::Settled { waited }) => text(format!(
                "Settled: nothing changed for {quiet_ms} ms (waited {} ms).",
                waited.as_millis()
            )),
            Ok(SettleOutcome::TimedOut) => text(self.still_changing(timeout_ms).await),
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
        let app = params.id.map(AppId::new);
        match request(self.sink.as_ref(), |reply| Command::FrameStats(app, reply)).await {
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
        match wait::for_change(self.sink.as_ref(), region, threshold, timeout).await {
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
        let batches = match params.history {
            Some(count) => self.annotations.recent(count),
            None => self.annotations.take_unread(),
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
        let resolve = params.resolve.unwrap_or(false);
        let replied = params.message.is_some();
        let id = params.id;
        if let Err(err) = self.annotations.reply(id, params.message, resolve) {
            return failure(err);
        }
        let done = match (replied, resolve) {
            (true, true) => format!("Replied to batch #{id} and marked it resolved."),
            (true, false) => format!("Replied to batch #{id}."),
            _ => format!("Marked batch #{id} resolved."),
        };
        text(format!("{done} The user sees it in the viewer."))
    }

    /// Why the screen did not settle, for the agent.
    async fn still_changing(&self, timeout_ms: u64) -> String {
        let stats = request(self.sink.as_ref(), |reply| Command::FrameStats(None, reply)).await;
        let rate = match stats {
            Ok(stats) => format!(" The visible app is drawing at {:.1} frames/s.", stats.fps),
            Err(_) => String::new(),
        };
        format!(
            "Still changing after {timeout_ms} ms.{rate} It may be animating; take a \
             screenshot, or raise min_changed_pixels to ignore small animations."
        )
    }

    async fn input(&self, action: InputAction, done: String) -> ToolResult {
        match request(self.sink.as_ref(), |reply| Command::Input(action, reply)).await {
            Ok(()) => text(done),
            Err(err) => failure(err),
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for WayaiServer {
    /// Runs the tool, then tells the agent about annotations it has not read yet.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let tool = request.name.clone();
        let context = ToolCallContext::new(self, request, context);
        let mut response = self.tool_router.call(context).await?;
        let unread = self.annotations.unread_ids();
        if tool != "annotations"
            && !unread.is_empty()
            && let CallToolResponse::Complete(result) = &mut response
        {
            result
                .content
                .push(ContentBlock::text(unread_note(&unread)));
        }
        Ok(response)
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("wayai", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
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

//! Tool arguments as the agent sends them. Converted to `wayai-core` types in the server.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::capture_plan::CapturePlan;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Action<T> {
    #[serde(flatten)]
    pub params: T,
    /// Return a screenshot this many ms after success (0–5000), or a time-lapse
    /// at 1–5 increasing offsets from completion, e.g. [0, 150, 500].
    #[serde(default)]
    #[schemars(with = "Option<CaptureOffsets>")]
    pub screenshot_ms: CapturePlan,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum CaptureOffsets {
    One(u64),
    Several(Vec<u64>),
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ButtonParam {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RegionParam {
    /// Left edge, in output pixels.
    pub x: u32,
    /// Top edge, in output pixels.
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScreenshotParams {
    /// Downscale factor from 0.05 to 1.0 (default 1.0). Scaled images no longer map 1:1 to
    /// input coordinates: divide image coordinates by the scale before clicking.
    pub scale: Option<f64>,
    /// Only return this part of the screen. Image coordinates are then relative to the
    /// region's top-left corner: add x and y before clicking.
    pub region: Option<RegionParam>,
    /// Draw unread annotations for the current app and screen size (default true).
    /// Pass false for a screenshot without markup.
    pub annotations: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PointParams {
    /// Output pixels from the left edge; same as full-size screenshot pixels.
    pub x: u32,
    /// Output pixels from the top edge; same as full-size screenshot pixels.
    pub y: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClickParams {
    pub x: u32,
    pub y: u32,
    /// Mouse button (default left).
    #[serde(default)]
    pub button: ButtonParam,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DragParams {
    pub from_x: u32,
    pub from_y: u32,
    pub to_x: u32,
    pub to_y: u32,
    /// Mouse button held during the drag (default left).
    #[serde(default)]
    pub button: ButtonParam,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SwipeParams {
    pub from_x: u32,
    pub from_y: u32,
    pub to_x: u32,
    pub to_y: u32,
    /// How long the finger takes, in milliseconds (default 300, at most 10000). Short
    /// swipes fling; long ones drag.
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PinchParams {
    /// Center of the pinch, in output pixels.
    pub x: u32,
    pub y: u32,
    /// Distance between the two fingers at the start, in pixels.
    pub from_distance: u32,
    /// Distance at the end: larger than `from_distance` zooms in, smaller zooms out.
    pub to_distance: u32,
    /// How long the fingers take, in milliseconds (default 400, at most 10000).
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScrollParams {
    /// Where to scroll, in output pixels.
    pub x: u32,
    pub y: u32,
    /// Wheel steps to the right (negative scrolls left). Default 0.
    #[serde(default)]
    pub dx: i32,
    /// Wheel steps down (negative scrolls up). Default 0.
    #[serde(default)]
    pub dy: i32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TypeTextParams {
    /// Text to type into the visible app. "\n" presses Return, "\t" presses Tab.
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct KeyParams {
    /// A key with optional modifiers joined by '+', e.g. "Return", "ctrl+s",
    /// "ctrl+shift+t", "alt+F4", "Escape", "Left". Keys use xkb names.
    pub key: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LaunchParams {
    /// Executable name (looked up in PATH) or path.
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Extra environment variables for the app.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Working directory (default: wayai's own).
    pub cwd: Option<String>,
    /// Screen size while this app is visible, as `WIDTHxHEIGHT`, e.g. "1080x1920" for a
    /// portrait phone app (default: the session's). The screen switches size with the
    /// visible app, so screenshots and clicks always map 1:1 to it.
    pub resolution: Option<String>,
    /// Start without taking the screen (default false), e.g. for a slow starter such as the
    /// Android emulator. Its windows stay behind the visible app until `switch_to`.
    #[serde(default)]
    pub background: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetResolutionParams {
    /// New screen size for the app, as `WIDTHxHEIGHT`, e.g. "1920x1080". Both sides even,
    /// from 320x200 up to 3840x2160.
    pub resolution: String,
    /// App id as returned by `launch` or `list_apps` (default: the visible app).
    pub app: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AppIdParams {
    /// App id as returned by `launch` or `list_apps`.
    pub id: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LogsParams {
    /// App id as returned by `launch` or `list_apps`.
    pub id: u32,
    /// Number of trailing lines per stream (default 200).
    pub lines: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WaitParams {
    /// How long to wait, in milliseconds (at most 60000).
    pub ms: u64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SaveGoldenParams {
    /// Name to save it under: letters, digits, '-', '_' and '.'. Saving again replaces it.
    pub name: String,
    /// Only this part of the screen; the whole screen if left out.
    pub region: Option<RegionParam>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AssertScreenParams {
    /// The golden to compare with, as given to `save_golden`.
    pub name: String,
    /// Allowed difference per color channel, 0 to 255 (default 8), for antialiasing and
    /// rendering noise.
    pub tolerance: Option<u8>,
    /// Differing pixels that still count as a match (default 0).
    pub max_differing_pixels: Option<usize>,
    /// Screen regions to leave out, e.g. a clock or a blinking cursor.
    pub ignore: Option<Vec<RegionParam>>,
    /// Keep comparing until the screen matches or this many milliseconds pass (default 0:
    /// compare once; at most 60000).
    pub timeout_ms: Option<u64>,
}

/// Where to look for text.
#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceParam {
    /// The accessibility tree when the app has a match, else OCR (default).
    #[default]
    Auto,
    /// Only the accessibility tree: exact names and roles.
    Accessibility,
    /// Only text recognized on screen.
    Ocr,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FindTextParams {
    /// The text to look for, e.g. a button or menu label. Case and a trailing ellipsis are
    /// ignored.
    pub text: String,
    /// Only elements with this accessible role, e.g. "push button", "menu item", "check box".
    pub role: Option<String>,
    #[serde(default)]
    pub source: SourceParam,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClickTextParams {
    /// The text of what to click, e.g. "Save" or "Open File".
    pub text: String,
    /// Only elements with this accessible role, e.g. "push button" or "menu item".
    pub role: Option<String>,
    /// Which match to click when several fit, as numbered by `find_text` (from 1).
    pub index: Option<usize>,
    #[serde(default)]
    pub button: ButtonParam,
    #[serde(default)]
    pub source: SourceParam,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordingParams {
    /// Name of the recording: letters, digits, '-', '_' and '.'.
    pub name: String,
    /// Maximum recording length in seconds (default 120 = 2 minutes, at most 3600).
    /// Recording stops automatically at this limit if `stop_recording` has not been called.
    pub max_duration_secs: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReplayParams {
    /// The recording to replay, as given to `start_recording`.
    pub name: String,
    /// How long each recorded screenshot may take to match again, in milliseconds
    /// (default 5000, at most 60000).
    pub checkpoint_timeout_ms: Option<u64>,
    /// Allowed difference per color channel when comparing screenshots (default 8).
    pub tolerance: Option<u8>,
    /// Kill running apps first; a replay starts from an empty screen (default false: fail
    /// if apps are running).
    pub kill_running: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FrameStatsParams {
    /// App id; the visible app if left out.
    pub id: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WaitUntilSettledParams {
    /// How long the screen must stay still to count as settled, in milliseconds (default
    /// 300, at most 10000).
    pub quiet_ms: Option<u64>,
    /// Pixels an app frame must change to count (default 50), so a blinking text cursor
    /// does not keep the screen from settling.
    pub min_changed_pixels: Option<u64>,
    /// Give up after this many milliseconds (default 10000, at most 60000).
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WaitForChangeParams {
    /// Give up after this many milliseconds (default 5000, at most 60000).
    pub timeout_ms: Option<u64>,
    /// Only watch this part of the screen.
    pub region: Option<RegionParam>,
    /// Pixels that must differ to count as a change (default 50). Small changes such as a
    /// blinking text cursor stay below it; raise it to ignore bigger animations.
    pub min_changed_pixels: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReplyAnnotationParams {
    /// The batch id, as `annotations` reports it.
    pub id: u32,
    /// A short message the user sees next to their annotation in the viewer, e.g. what you
    /// changed or a question.
    pub message: Option<String>,
    /// Mark the batch done once you have handled it.
    pub resolve: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AnnotationsParams {
    /// Return the last N batches, read or not, instead of only the unread ones.
    pub history: Option<usize>,
}

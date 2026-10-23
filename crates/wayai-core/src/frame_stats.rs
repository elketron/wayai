use std::time::Duration;

use crate::AppId;

/// How an app has been drawing, measured from the buffers it committed. A frame is a commit
/// with a new buffer and some damage, from any of the app's surfaces.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameStats {
    pub app: AppId,
    /// Since the app was launched (or last restarted).
    pub uptime: Duration,
    /// From launch to the first frame; `None` while it has not drawn.
    pub time_to_first_frame: Option<Duration>,
    pub total_frames: u64,
    /// The period the figures below cover: the last few seconds.
    pub window: Duration,
    pub frames_in_window: usize,
    /// Frames per second over the window. Low for an app that is idle, which is normal.
    pub fps: f64,
    /// Typical time between frames while drawing continuously.
    pub median_interval: Option<Duration>,
    /// Frames that came much later than the median interval while drawing continuously
    /// (more than twice it, and over 25 ms). Pauses over a second count as idle, not jank.
    pub janky_frames: usize,
    /// The longest such late frame.
    pub longest_stall: Option<Duration>,
    /// Since the app's last frame; `None` if it never drew.
    pub since_last_frame: Option<Duration>,
}

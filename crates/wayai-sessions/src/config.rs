use std::path::PathBuf;
use std::time::Duration;

use wayai_core::{RecordingName, Resolution};

/// Settings for [`crate::SessionRegistry`].
#[derive(Debug, Clone)]
pub struct SessionRegistryConfig {
    /// Allow viewer input in each session.
    pub drive_enabled: bool,
    /// Directory where session recordings are stored.
    pub recordings_root: PathBuf,
    /// Maximum number of compositors that may run at once.
    pub max_sessions: usize,
    /// Close sessions with no MCP activity for this long; `None` disables reaping.
    pub idle_timeout: Option<Duration>,
    /// Optional recording name from `--record`; newly created sessions start recording automatically.
    pub auto_record: Option<RecordingName>,
    /// Initial output resolution for auto-started recordings.
    pub default_resolution: Resolution,
}

use std::path::PathBuf;

use crate::AppId;

/// How to start an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    /// Executable name or path; looked up in `PATH` like a shell would.
    pub command: String,
    pub args: Vec<String>,
    /// Set on top of wayai's own environment, after wayai's Wayland defaults.
    pub env: Vec<(String, String)>,
    /// Working directory; wayai's own if `None`.
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppStatus {
    Running,
    /// `code` is set for a normal exit, `signal` when the process was killed by a signal.
    Exited {
        code: Option<i32>,
        signal: Option<i32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    pub id: AppId,
    /// The command line as launched, for display.
    pub command: String,
    pub pid: u32,
    pub status: AppStatus,
    /// Whether one of the app's windows is the one on screen.
    pub visible: bool,
    /// Title of the app's topmost window, if it has one.
    pub title: Option<String>,
    /// Size of the app's topmost window, if it has one.
    pub size: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppLogs {
    pub id: AppId,
    pub status: AppStatus,
    pub stdout: String,
    pub stderr: String,
    /// True if older output was dropped to stay within wayai's per-app log limit.
    pub truncated: bool,
}

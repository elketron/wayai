use std::path::PathBuf;

use crate::{AppId, Resolution};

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
    /// Screen size while this app is visible; the session's resolution if `None`.
    pub resolution: Option<Resolution>,
    /// Start without taking the screen: the app's windows go to the bottom of the stack
    /// until it is switched to.
    pub background: bool,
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
    /// Screen size while this app is visible.
    pub resolution: Resolution,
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

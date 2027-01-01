use wayai_core::{AppInfo, AppStatus, Reply};

/// A command waiting for an app's process to exit.
#[derive(Debug)]
pub enum ExitWaiter {
    Kill(Reply<AppInfo>),
    Restart(Reply<AppInfo>),
}

/// A process group may still contain children after the leader exits.
#[derive(Debug, Clone, Copy)]
pub(super) enum StopState {
    Running,
    Terminating,
    LeaderExited(AppStatus),
    Escalated,
}

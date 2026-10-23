use wayai_core::{AppInfo, Reply};

/// A command waiting for an app's process to exit.
#[derive(Debug)]
pub enum ExitWaiter {
    Kill(Reply<AppInfo>),
    Restart(Reply<AppInfo>),
}

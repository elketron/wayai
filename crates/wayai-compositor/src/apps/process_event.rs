use wayai_core::{AppId, AppStatus};

/// Sent from an app's process threads to the event loop.
#[derive(Debug)]
pub struct ProcessEvent {
    pub app: AppId,
    /// Which run of the app this is from; events from a run before a restart are ignored.
    pub run: u32,
    pub kind: ProcessEventKind,
}

#[derive(Debug)]
pub enum ProcessEventKind {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    /// The process exited and its output has been read (or given up on).
    Exited(AppStatus),
}

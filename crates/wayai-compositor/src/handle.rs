use smithay::reexports::calloop::channel::Sender;
use wayai_core::{Command, CommandError, CommandSink};

/// Sends commands to a running compositor. Cheap to clone. The compositor stops once every
/// handle is dropped.
#[derive(Debug, Clone)]
pub struct CompositorHandle {
    sender: Sender<Command>,
}

impl CompositorHandle {
    pub(crate) fn new(sender: Sender<Command>) -> Self {
        Self { sender }
    }
}

impl CommandSink for CompositorHandle {
    fn send(&self, command: Command) -> Result<(), CommandError> {
        self.sender
            .send(command)
            .map_err(|_| CommandError::CompositorStopped)
    }
}

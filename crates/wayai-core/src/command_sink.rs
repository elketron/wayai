use crate::{Command, CommandError};

/// Delivers commands to the compositor. Implemented by the compositor's handle, so the MCP
/// side can drive it without depending on smithay.
pub trait CommandSink: Send + Sync {
    /// # Errors
    /// Returns [`CommandError::CompositorStopped`] if the compositor is no longer running.
    fn send(&self, command: Command) -> Result<(), CommandError>;
}

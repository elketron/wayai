use std::sync::Arc;

use crate::CommandSink;

/// One running Wayland compositor backing a session.
pub trait ManagedCompositor: Send + 'static {
    /// Handle for sending commands to this compositor.
    fn sink(&self) -> Arc<dyn CommandSink>;

    /// Stops the compositor and its apps, waiting for the compositor thread to finish.
    /// May block; call off an async executor thread.
    fn shutdown(self: Box<Self>);
}

/// Spawns a fresh Wayland compositor for each new session.
pub trait CompositorFactory: Send + Sync + 'static {
    /// Starts a new compositor instance. May block while the compositor initializes.
    ///
    /// # Errors
    /// Returns a human-readable reason if the compositor could not be started.
    fn spawn(&self) -> Result<Box<dyn ManagedCompositor>, String>;
}

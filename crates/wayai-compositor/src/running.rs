use std::ffi::{OsStr, OsString};
use std::thread::JoinHandle;

use crate::{CompositorError, CompositorHandle};

/// A compositor running on its own thread.
#[derive(Debug)]
pub struct RunningCompositor {
    handle: CompositorHandle,
    socket_name: OsString,
    thread: JoinHandle<Result<(), CompositorError>>,
}

impl RunningCompositor {
    pub(crate) fn new(
        handle: CompositorHandle,
        socket_name: OsString,
        thread: JoinHandle<Result<(), CompositorError>>,
    ) -> Self {
        Self {
            handle,
            socket_name,
            thread,
        }
    }

    #[must_use]
    pub fn handle(&self) -> &CompositorHandle {
        &self.handle
    }

    /// Value for `WAYLAND_DISPLAY` in apps that should connect to this compositor.
    #[must_use]
    pub fn socket_name(&self) -> &OsStr {
        &self.socket_name
    }

    /// Drops this handle and waits for the compositor to stop. It stops once no other
    /// [`CompositorHandle`] clones remain.
    ///
    /// # Errors
    /// Returns the error the event loop stopped with, or [`CompositorError::Panicked`].
    pub fn join(self) -> Result<(), CompositorError> {
        drop(self.handle);
        self.thread.join().map_err(|_| CompositorError::Panicked)?
    }
}

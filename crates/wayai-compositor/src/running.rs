use std::ffi::{OsStr, OsString};
use std::sync::Arc;
use std::thread::JoinHandle;

use smithay::reexports::calloop::LoopSignal;
use wayai_core::{CommandSink, ManagedCompositor};

use crate::{CompositorError, CompositorHandle};

/// A compositor running on its own thread. Dropping it stops the compositor and waits for
/// it, like [`RunningCompositor::shutdown`], so its renderer is torn down before the process
/// can exit (a GPU driver torn down by `exit` while a compositor still uses it crashes).
#[derive(Debug)]
pub struct RunningCompositor {
    /// `None` only while `join` or `shutdown` consume `self`.
    handle: Option<CompositorHandle>,
    socket_name: OsString,
    signal: LoopSignal,
    /// `None` once joined.
    thread: Option<JoinHandle<Result<(), CompositorError>>>,
}

impl RunningCompositor {
    pub(crate) fn new(
        handle: CompositorHandle,
        socket_name: OsString,
        signal: LoopSignal,
        thread: JoinHandle<Result<(), CompositorError>>,
    ) -> Self {
        Self {
            handle: Some(handle),
            socket_name,
            signal,
            thread: Some(thread),
        }
    }

    /// The handle to send commands through.
    ///
    /// # Panics
    /// Never: the handle is only taken while `join` or `shutdown` consume `self`.
    #[must_use]
    pub fn handle(&self) -> &CompositorHandle {
        self.handle
            .as_ref()
            .expect("the handle is only taken by `join`, which consumes self")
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
    pub fn join(mut self) -> Result<(), CompositorError> {
        self.wait()
    }

    /// Stops the compositor now, even if other handles remain, and waits for it. Running
    /// apps get SIGTERM followed by SIGKILL after the grace period.
    ///
    /// # Errors
    /// Returns the error the event loop stopped with, or [`CompositorError::Panicked`].
    pub fn shutdown(mut self) -> Result<(), CompositorError> {
        self.stop();
        self.wait()
    }

    fn stop(&self) {
        self.signal.stop();
        self.signal.wakeup();
    }

    /// Drops our handle and joins the thread, once.
    fn wait(&mut self) -> Result<(), CompositorError> {
        self.handle = None;
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        thread.join().map_err(|_| CompositorError::Panicked)?
    }
}

impl Drop for RunningCompositor {
    fn drop(&mut self) {
        if self.thread.is_none() {
            return;
        }
        self.stop();
        if let Err(err) = self.wait() {
            tracing::warn!(%err, "compositor stopped with an error");
        }
    }
}

impl ManagedCompositor for RunningCompositor {
    fn sink(&self) -> Arc<dyn CommandSink> {
        Arc::new(self.handle().clone())
    }

    fn shutdown(self: Box<Self>) {
        if let Err(err) = (*self).shutdown() {
            tracing::warn!(%err, "compositor stopped with an error");
        }
    }
}

use std::sync::mpsc;
use std::thread;

use crate::{CompositorConfig, CompositorError, CompositorHandle, RunningCompositor, event_loop};

/// Starts the compositor on its own thread and returns once its Wayland socket is listening.
///
/// # Errors
/// Returns an error if the socket, display, renderer or thread could not be created.
pub fn spawn(config: CompositorConfig) -> Result<RunningCompositor, CompositorError> {
    let (ready_tx, ready_rx) = mpsc::channel();
    let thread = thread::Builder::new()
        .name("compositor".into())
        .spawn(move || event_loop::run(&config, &ready_tx))?;

    // `run` always reports before returning, so a closed channel means the thread panicked.
    let ready = ready_rx
        .recv()
        .map_err(|_| CompositorError::StartupAborted)?;
    let (sender, socket_name, signal) = ready?;
    Ok(RunningCompositor::new(
        CompositorHandle::new(sender),
        socket_name,
        signal,
        thread,
    ))
}

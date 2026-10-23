use crate::{Command, CommandError, CommandSink, Reply};

/// Sends a command built by `make` and waits for its reply.
///
/// # Errors
/// Returns the compositor's error, or [`CommandError::CompositorStopped`] if it went away.
pub async fn request<T>(
    sink: &dyn CommandSink,
    make: impl FnOnce(Reply<T>) -> Command,
) -> Result<T, CommandError> {
    let (reply, response) = oneshot::channel();
    sink.send(make(reply))?;
    response
        .await
        .map_err(|_| CommandError::CompositorStopped)?
}

/// Blocking version of [`request`], for tests and non-async callers.
///
/// # Errors
/// Returns the compositor's error, or [`CommandError::CompositorStopped`] if it went away.
pub fn request_blocking<T>(
    sink: &dyn CommandSink,
    make: impl FnOnce(Reply<T>) -> Command,
) -> Result<T, CommandError> {
    let (reply, response) = oneshot::channel();
    sink.send(make(reply))?;
    response
        .recv()
        .map_err(|_| CommandError::CompositorStopped)?
}

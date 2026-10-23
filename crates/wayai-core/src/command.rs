use crate::{CommandError, Screenshot};

/// Where the compositor sends the result of a [`Command`].
pub type Reply<T> = oneshot::Sender<Result<T, CommandError>>;

/// A request from the MCP side to the compositor. Each variant carries its own reply channel.
#[derive(Debug)]
pub enum Command {
    /// Render the visible app and return the output's pixels.
    Screenshot(Reply<Screenshot>),
}

//! Shared contract between the wayai compositor and MCP server.
//!
//! Depends on neither smithay nor tokio, so both sides can use it freely.

mod app_id;
mod command;
mod command_sink;
mod error;
mod request;
mod resolution;
mod screenshot;

pub use app_id::AppId;
pub use command::{Command, Reply};
pub use command_sink::CommandSink;
pub use error::{CommandError, ResolutionError, ScreenshotError};
pub use request::{request, request_blocking};
pub use resolution::Resolution;
pub use screenshot::Screenshot;

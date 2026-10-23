//! Shared contract between the wayai compositor and MCP server.
//!
//! Depends on neither smithay nor tokio, so both sides can use it freely.

mod app_id;
mod error;
mod resolution;

pub use app_id::AppId;
pub use error::ResolutionError;
pub use resolution::Resolution;

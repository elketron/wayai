//! MCP server for wayai.
//!
//! Exposes the agent's tools over streamable HTTP and translates each tool call into a
//! `wayai-core` command for the compositor. Never sees smithay types.

mod image;
mod params;
mod serve;
mod server;
mod tool_result;
mod views;
mod wait;

pub use serve::{router, serve};
pub use server::WayaiServer;

//! MCP server for wayai.
//!
//! Exposes the agent's tools over streamable HTTP and translates each tool call into a
//! `wayai-core` command for the compositor. Never sees smithay types.

mod assertion;
mod golden;
mod golden_error;
mod golden_store;
mod image;
mod params;
mod replay;
mod serve;
mod server;
mod shared;
mod tool_result;
mod views;
mod wait;

pub use golden_store::GoldenStore;
pub use serve::{router, serve};
pub use server::WayaiServer;
pub use shared::Shared;

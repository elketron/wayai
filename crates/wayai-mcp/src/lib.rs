//! MCP server for wayai.
//!
//! Exposes the agent's tools over streamable HTTP and translates each tool call into a
//! `wayai-core` command for the compositor. Never sees smithay types.

mod assertion;
mod capture_plan;
mod golden;
mod golden_error;
mod golden_store;
mod image;
mod lookup;
mod params;
mod record_call;
mod replay;
mod serve;
mod server;
mod session_backing;
mod session_request;
mod shared;
mod text_choice;
mod text_finder;
mod tool_result;
mod views;
mod wait;

pub use golden_store::GoldenStore;
pub use serve::{router, serve, serve_sessions, sessions_router};
pub use server::WayaiServer;
pub use shared::Shared;
pub use text_finder::TextFinder;

//! MCP server for wayai.
//!
//! Exposes the agent's tools over streamable HTTP and translates each tool call into a
//! `wayai-core` command for the compositor. Never sees smithay types.

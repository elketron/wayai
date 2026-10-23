//! Building tool results. Failures the agent can act on are tool errors (`isError`), not
//! protocol errors, so the agent sees the message.

use rmcp::ErrorData;
use rmcp::model::{CallToolResult, ContentBlock};
use serde::Serialize;

pub type ToolResult = Result<CallToolResult, ErrorData>;

#[expect(clippy::unnecessary_wraps, reason = "every tool returns a ToolResult")]
pub fn text(message: impl Into<String>) -> ToolResult {
    Ok(CallToolResult::success(vec![ContentBlock::text(message)]))
}

pub fn json(value: &impl Serialize) -> ToolResult {
    let body = serde_json::to_string_pretty(value)
        .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
    text(body)
}

#[expect(clippy::unnecessary_wraps, reason = "every tool returns a ToolResult")]
pub fn failure(error: impl std::fmt::Display) -> ToolResult {
    Ok(CallToolResult::error(vec![ContentBlock::text(
        error.to_string(),
    )]))
}

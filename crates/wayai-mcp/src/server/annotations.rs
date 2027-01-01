use crate::params::{AnnotationsParams, ReplyAnnotationParams};
use crate::tool_result::{ToolResult, failure, text};
use crate::{Shared, image, views};
use rmcp::{
    ErrorData,
    model::{CallToolResult, ContentBlock},
};

pub(super) fn annotations(shared: &Shared, params: &AnnotationsParams) -> ToolResult {
    let batches = match params.history {
        Some(count) => shared.annotations.recent(count),
        None => shared.annotations.take_unread(),
    };
    if batches.is_empty() {
        return text("No unread annotations.");
    }
    let mut content = Vec::new();
    for stored in &batches {
        let view = serde_json::to_string_pretty(&views::batch_view(stored))
            .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
        let batch = &stored.batch;
        let frame = batch.frame.annotated(&batch.annotations);
        let png = image::png_base64(&frame)
            .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
        content.push(ContentBlock::text(view));
        content.push(ContentBlock::image(png, "image/png"));
    }
    Ok(CallToolResult::success(content))
}

pub(super) fn reply_annotation(shared: &Shared, params: ReplyAnnotationParams) -> ToolResult {
    let resolve = params.resolve.unwrap_or(false);
    let replied = params.message.is_some();
    let id = params.id;
    if let Err(err) = shared.annotations.reply(id, params.message, resolve) {
        return failure(err);
    }
    let done = match (replied, resolve) {
        (true, true) => format!("Replied to batch #{id} and marked it resolved."),
        (true, false) => format!("Replied to batch #{id}."),
        _ => format!("Marked batch #{id} resolved."),
    };
    text(format!("{done} The user sees it in the viewer."))
}

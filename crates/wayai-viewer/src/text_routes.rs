//! The page's text boxes: what OCR reads on a frame the page was sent. Viewer chrome only;
//! agent screenshots never show them.

use std::sync::{Arc, PoisonError};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use wayai_find::{FindError, matching, ocr};

use crate::viewer_state::ViewerState;

/// The labels OCR finds on frame `seq` (its sequence number in the stream): `{seq, width, height, labels: [{text, x, y, width,
/// height}]}` in frame pixels. 404 once the frame is no longer kept; 503 without tesseract.
pub async fn boxes(State(state): State<ViewerState>, Path(seq): Path<u64>) -> Response {
    boxes_for(&state, seq).await
}

pub async fn boxes_for(state: &ViewerState, seq: u64) -> Response {
    if let Some(cached) = cached(state, seq) {
        return Json(cached.as_ref().clone()).into_response();
    }
    let Some(frame) = state.feed.frame(seq) else {
        return (StatusCode::NOT_FOUND, "that frame is no longer kept").into_response();
    };
    let runs = match ocr::read_screenshot(&frame.image, &state.ocr_lang).await {
        Ok(runs) => runs,
        Err(err @ (FindError::OcrMissing | FindError::OcrLanguageMissing { .. })) => {
            return (StatusCode::SERVICE_UNAVAILABLE, err.to_string()).into_response();
        }
        Err(err) => return (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    };
    let labels: Vec<Value> = runs
        .iter()
        .map(|run| {
            let region = matching::bounds(run);
            json!({
                "text": matching::joined(run),
                "x": region.origin().x(),
                "y": region.origin().y(),
                "width": region.size().width(),
                "height": region.size().height(),
            })
        })
        .collect();
    let size = frame.image.resolution();
    let body = Arc::new(json!({
        "seq": seq,
        "width": size.width(),
        "height": size.height(),
        "labels": labels,
    }));
    *state
        .text_boxes
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some((seq, Arc::clone(&body)));
    Json(body.as_ref().clone()).into_response()
}

fn cached(state: &ViewerState, seq: u64) -> Option<Arc<Value>> {
    let cache = state
        .text_boxes
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    cache
        .as_ref()
        .filter(|(cached, _)| *cached == seq)
        .map(|(_, body)| Arc::clone(body))
}

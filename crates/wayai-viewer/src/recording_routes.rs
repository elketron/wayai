//! Playing recordings back in the browser: a list at `/view/recordings`, a player per
//! recording, and the data the player loads.

use std::path::Path as FsPath;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use serde_json::{Value, json};
use wayai_core::RecordingName;
use wayai_record::RecordError;

use crate::recording_page;
use crate::viewer_state::ViewerState;

/// Frames and checkpoints never change once written.
const IMMUTABLE: &str = "public, max-age=31536000, immutable";

pub async fn list(State(state): State<ViewerState>) -> Response {
    list_in(state.recorder.root())
}

pub fn list_in(root: &FsPath) -> Response {
    match wayai_record::list(root) {
        Ok(recordings) => Html(recording_page::list_html(&recordings)).into_response(),
        Err(err) => error(&err),
    }
}

pub async fn player(Path(name): Path<String>) -> Response {
    match RecordingName::new(&name) {
        Ok(name) => Html(recording_page::player_html(&name)).into_response(),
        Err(err) => (StatusCode::NOT_FOUND, err.to_string()).into_response(),
    }
}

/// The recording's metadata, frame times and events, for the player.
pub async fn timeline(State(state): State<ViewerState>, Path(name): Path<String>) -> Response {
    let active = state.recorder.active();
    timeline_in(state.recorder.root(), &name, |rec| {
        active.as_ref() == Some(rec)
    })
}

pub fn timeline_in(
    root: &FsPath,
    name: &str,
    is_active: impl FnOnce(&RecordingName) -> bool,
) -> Response {
    let Ok(name) = RecordingName::new(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match wayai_record::load(root, &name) {
        Ok(timeline) => {
            let body: Value = json!({
                "name": name.as_str(),
                "recording": is_active(&name),
                "meta": timeline.meta,
                "frames": timeline.frames,
                "events": timeline.events,
            });
            Json(body).into_response()
        }
        Err(err) => error(&err),
    }
}

pub async fn frame(
    State(state): State<ViewerState>,
    Path((name, index)): Path<(String, u32)>,
) -> Response {
    frame_in(state.recorder.root(), &name, index)
}

pub fn frame_in(root: &FsPath, name: &str, index: u32) -> Response {
    let Ok(name) = RecordingName::new(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match wayai_record::frame(root, &name, index) {
        Ok(jpeg) => image(jpeg, "image/jpeg"),
        Err(err) => error(&err),
    }
}

pub async fn checkpoint(
    State(state): State<ViewerState>,
    Path((name, file)): Path<(String, String)>,
) -> Response {
    checkpoint_in(state.recorder.root(), &name, &file)
}

pub fn checkpoint_in(root: &FsPath, name: &str, file: &str) -> Response {
    let Ok(name) = RecordingName::new(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let path = format!("checkpoints/{file}");
    match wayai_record::checkpoint(root, &name, &path) {
        Ok(png) => image(png, "image/png"),
        Err(err) => error(&err),
    }
}

fn image(bytes: Vec<u8>, content_type: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, IMMUTABLE),
        ],
        bytes,
    )
        .into_response()
}

fn error(err: &RecordError) -> Response {
    let status = match err {
        RecordError::NotFound { .. } | RecordError::Io { .. } => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, err.to_string()).into_response()
}

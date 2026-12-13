use std::sync::Arc;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{Html, Response};
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use serde_json::{Value, json};
use wayai_core::{Annotation, AnnotationStore, Command, CommandSink, request};
use wayai_record::Recorder;

use crate::annotation_input::{self, BatchInput};
use crate::annotation_status::{self, BatchStatusView};
use crate::frame_feed::FrameFeed;
use crate::viewer_state::ViewerState;
use crate::{host_guard, page, recording_routes, text_routes};

/// The viewer's routes. With `loopback_only`, requests must name a loopback host.
/// Call from within a tokio runtime: it starts the frame capture task.
pub fn router(
    sink: Arc<dyn CommandSink>,
    store: Arc<AnnotationStore>,
    recorder: Recorder,
    ocr_lang: &str,
    loopback_only: bool,
) -> Router {
    let state = ViewerState {
        feed: FrameFeed::start(Arc::clone(&sink)),
        store,
        sink,
        recorder,
        ocr_lang: ocr_lang.to_owned(),
        text_boxes: Arc::default(),
    };
    let router = Router::new()
        .route("/view", get(Html(page::HTML)))
        .route("/view/ws", get(stream))
        .route("/view/annotations", post(annotate).get(statuses))
        .route("/view/text/{seq}", get(text_routes::boxes))
        .route("/view/recordings", get(recording_routes::list))
        .route("/view/recordings/{name}", get(recording_routes::player))
        .route(
            "/view/recordings/{name}/timeline",
            get(recording_routes::timeline),
        )
        .route(
            "/view/recordings/{name}/frames/{index}",
            get(recording_routes::frame),
        )
        .route(
            "/view/recordings/{name}/checkpoints/{file}",
            get(recording_routes::checkpoint),
        )
        .with_state(state);
    if loopback_only {
        return router.layer(middleware::from_fn(host_guard::loopback_only));
    }
    router
}

async fn stream(upgrade: WebSocketUpgrade, State(state): State<ViewerState>) -> Response {
    upgrade.on_upgrade(move |socket| send_frames(socket, state.feed))
}

/// Sends the current frame, then every new one, until the viewer goes away. Each message is
/// the frame's sequence number (8 bytes, big-endian) followed by the JPEG.
pub(crate) async fn send_frames(mut socket: WebSocket, feed: FrameFeed) {
    let mut frames = feed.subscribe();
    loop {
        let frame = frames.borrow_and_update().clone();
        if !frame.jpeg.is_empty() {
            let mut message = frame.seq.to_be_bytes().to_vec();
            message.extend_from_slice(&frame.jpeg);
            if socket.send(Message::Binary(message.into())).await.is_err() {
                return;
            }
        }
        if frames.changed().await.is_err() {
            return;
        }
    }
}

/// The batches the person sent, oldest first, with the agent's replies.
async fn statuses(State(state): State<ViewerState>) -> Json<Vec<BatchStatusView>> {
    statuses_for(&state)
}

pub(crate) fn statuses_for(state: &ViewerState) -> Json<Vec<BatchStatusView>> {
    Json(
        state
            .store
            .statuses()
            .into_iter()
            .map(annotation_status::view)
            .collect(),
    )
}

/// Stores a batch from the page with the frame it was drawn on (or the current screen if
/// that frame is no longer kept) and the app visible now.
async fn annotate(
    State(state): State<ViewerState>,
    Json(batch): Json<BatchInput>,
) -> Result<Json<Value>, (StatusCode, String)> {
    annotate_for(&state, batch).await
}

pub(crate) async fn annotate_for(
    state: &ViewerState,
    batch: BatchInput,
) -> Result<Json<Value>, (StatusCode, String)> {
    let unavailable =
        |err: wayai_core::CommandError| (StatusCode::SERVICE_UNAVAILABLE, err.to_string());
    let frame = match state.feed.frame(batch.frame) {
        Some(frame) => frame,
        None => request(state.sink.as_ref(), Command::Screenshot)
            .await
            .map_err(unavailable)?,
    };
    let annotations = annotation_input::convert(batch.annotations, frame.resolution())
        .map_err(|err| (StatusCode::UNPROCESSABLE_ENTITY, err))?;
    let apps = request(state.sink.as_ref(), Command::ListApps)
        .await
        .map_err(unavailable)?;
    let app = apps.iter().find(|app| app.visible).map(|app| app.id);
    let marks = annotations.len();
    let comments = annotations
        .iter()
        .filter_map(|annotation| match annotation {
            Annotation::Comment { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    let id = state.store.submit(app, annotations, frame);
    state.recorder.log_annotation(id, marks, comments);
    tracing::info!(id, "annotation batch received");
    Ok(Json(json!({ "id": id })))
}

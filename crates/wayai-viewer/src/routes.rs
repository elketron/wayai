use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::{Html, Response};
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use wayai_core::{Annotation, AnnotationStore, Command, CommandSink, DriveControl, request};
use wayai_record::Recorder;

use crate::annotation_input::{self, BatchInput};
use crate::annotation_status::{self, BatchStatusView};
use crate::drive_connection::DriveConnection;
use crate::frame_feed::FrameFeed;
use crate::viewer_state::ViewerState;
use crate::{host_guard, page, recording_routes, text_routes};

/// The viewer's routes. With `loopback_only`, requests must name a loopback host. `drive`
/// decides whether a person may drive from the page, and is shared with the MCP server.
/// Call from within a tokio runtime: it starts the frame capture task.
pub fn router(
    sink: Arc<dyn CommandSink>,
    store: Arc<AnnotationStore>,
    recorder: Recorder,
    drive: Arc<DriveControl>,
    ocr_lang: &str,
    loopback_only: bool,
) -> Router {
    let state = ViewerState {
        feed: FrameFeed::start(Arc::clone(&sink), Arc::clone(&drive)),
        store,
        sink,
        recorder,
        drive,
        ocr_lang: ocr_lang.to_owned(),
        text_boxes: Arc::default(),
    };
    let page = Html(page::html(state.drive.is_enabled()));
    let page_without_drive = Html(page::html(false));
    let bare = Html(page::bare().to_owned());
    let router = Router::new()
        .route(
            "/view",
            get(move |RawQuery(query): RawQuery| {
                std::future::ready(if page::wants_bare(query.as_deref()) {
                    bare.clone()
                } else if page::wants_drive_hidden(query.as_deref()) {
                    page_without_drive.clone()
                } else {
                    page.clone()
                })
            }),
        )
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

/// Longest message the page may send; its input messages are tiny.
const MAX_MESSAGE_BYTES: usize = 4096;

pub(crate) async fn stream(
    upgrade: WebSocketUpgrade,
    State(state): State<ViewerState>,
) -> Response {
    upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| serve_socket(socket, state))
}

/// Streams frames to the page and reads its drive messages until either side goes away.
/// Whatever the person still holds is released when the connection ends.
async fn serve_socket(socket: WebSocket, state: ViewerState) {
    let (sender, mut receiver) = socket.split();
    let frames = send_frames(sender, state.feed);
    tokio::pin!(frames);
    let mut drive = DriveConnection::new(state.drive, state.sink, state.recorder);
    loop {
        let receive = async {
            match drive.motion_due() {
                Some(due) => tokio::time::timeout_at(due, receiver.next()).await,
                None => Ok(receiver.next().await),
            }
        };
        let next = tokio::select! {
            () = &mut frames => break,
            next = receive => next,
        };
        match next {
            Err(_elapsed) => drive.flush_motion().await,
            Ok(Some(Ok(Message::Text(text)))) => drive.handle(text.as_str()).await,
            Ok(Some(Ok(_other))) => {}
            Ok(Some(Err(_)) | None) => break,
        }
    }
    drive.finish().await;
}

/// Sends the current frame, then every new one, until the viewer goes away. Each message is
/// the frame's sequence number (8 bytes, big-endian) followed by the JPEG.
async fn send_frames(mut socket: SplitSink<WebSocket, Message>, feed: FrameFeed) {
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
            Annotation::Comment { text, .. }
            | Annotation::Box {
                text: Some(text), ..
            } => Some(text.clone()),
            _ => None,
        })
        .collect();
    let id = state.store.submit(app, annotations, frame);
    state.recorder.log_annotation(id, marks, comments);
    tracing::info!(id, "annotation batch received");
    Ok(Json(json!({ "id": id })))
}

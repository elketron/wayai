use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router, middleware};
use serde_json::{Value, json};
use wayai_core::{Command, SessionError, SessionId, request};
use wayai_sessions::SessionRegistry;

use crate::annotation_input::BatchInput;
use crate::sessions_state::SessionsViewerState;
use crate::{host_guard, page, recording_routes, routes, text_routes};

/// Cap on querying a session's visible app when listing sessions, so one slow compositor
/// never stalls the viewer's session switcher.
const APP_QUERY_TIMEOUT: Duration = Duration::from_millis(250);

/// Multi-session viewer routes: `/view` with a session switcher, direct `/view/sessions/{id}`
/// URLs, session-scoped streams/annotations/OCR, `DELETE /view/sessions/{id}`, and shared
/// recordings playback.
pub fn sessions_router(
    registry: Arc<SessionRegistry>,
    ocr_lang: &str,
    loopback_only: bool,
) -> Router {
    let enabled = registry.drive_enabled();
    let state = SessionsViewerState::new(registry, ocr_lang);
    let render = move |axum::extract::RawQuery(query): axum::extract::RawQuery| async move {
        let query = query.as_deref();
        if page::wants_bare(query) {
            Html(page::bare().to_owned())
        } else {
            Html(page::sessions_html(
                enabled && !page::wants_drive_hidden(query),
            ))
        }
    };
    let router = Router::new()
        .route(
            "/view",
            get(
                move |axum::extract::RawQuery(query): axum::extract::RawQuery| async move {
                    Html(page::sessions_html(
                        enabled && !page::wants_drive_hidden(query.as_deref()),
                    ))
                },
            ),
        )
        .route("/view/sessions", get(list_sessions))
        .route("/view/sessions/{id}", get(render).delete(close_session))
        .route("/view/sessions/{id}/ws", get(stream_session))
        .route(
            "/view/sessions/{id}/annotations",
            post(annotate_session).get(session_statuses),
        )
        .route("/view/sessions/{id}/text/{seq}", get(session_text_boxes))
        .route("/view/recordings", get(list_recordings))
        .route("/view/recordings/{name}", get(recording_routes::player))
        .route("/view/recordings/{name}/timeline", get(recording_timeline))
        .route(
            "/view/recordings/{name}/frames/{index}",
            get(recording_frame),
        )
        .route(
            "/view/recordings/{name}/checkpoints/{file}",
            get(recording_checkpoint),
        )
        .with_state(state);
    if loopback_only {
        return router.layer(middleware::from_fn(host_guard::loopback_only));
    }
    router
}

/// Active sessions with their visible app label, for the viewer's session switcher.
async fn list_sessions(State(state): State<SessionsViewerState>) -> Json<Vec<Value>> {
    let infos = state.registry().list();
    let mut out = Vec::with_capacity(infos.len());
    for info in infos {
        let session = SessionId::new(&info.id)
            .ok()
            .and_then(|id| state.registry().get(&id));
        let Some(session) = session else {
            continue;
        };
        let apps = app_labels(&session).await;
        let visible_app = apps
            .iter()
            .find(|(_, visible)| *visible)
            .map(|(label, _)| label);
        out.push(json!({
            "id": info.id,
            "named": info.named,
            "client": info.client,
            "clients": info.clients,
            "visible_app": visible_app,
            "apps": apps.iter().map(|(label,_)| label).collect::<Vec<_>>(),
            "size_locked": session.drive().size_locked(),
            "unread_annotations": info.unread_annotations,
            "recording": info.recording,
            "created_secs_ago": info.created_secs_ago,
            "idle_secs": info.idle_secs,
        }));
    }
    Json(out)
}

async fn app_labels(session: &wayai_sessions::Session) -> Vec<(String, bool)> {
    let sink = session.sink();
    let apps = tokio::time::timeout(APP_QUERY_TIMEOUT, request(sink.as_ref(), Command::ListApps))
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default();
    apps.into_iter()
        .map(|app| {
            (
                app.title.unwrap_or_else(|| {
                    app.command
                        .split_whitespace()
                        .next()
                        .unwrap_or("app")
                        .to_owned()
                }),
                app.visible,
            )
        })
        .collect()
}

async fn close_session(
    State(state): State<SessionsViewerState>,
    Path(raw_id): Path<String>,
) -> Response {
    let Ok(id) = SessionId::new(&raw_id) else {
        return (StatusCode::NOT_FOUND, "unknown session").into_response();
    };
    match state.registry().close(&id).await {
        Ok(()) => Json(json!({ "closed": id.as_str() })).into_response(),
        Err(SessionError::NotFound(_)) => {
            (StatusCode::NOT_FOUND, "session not found").into_response()
        }
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

async fn stream_session(
    upgrade: WebSocketUpgrade,
    State(state): State<SessionsViewerState>,
    Path(id): Path<String>,
) -> Response {
    let Some(viewer) = state.viewer_state(&id) else {
        return (StatusCode::NOT_FOUND, "session not found").into_response();
    };
    routes::stream(upgrade, State(viewer)).await
}

async fn session_statuses(
    State(state): State<SessionsViewerState>,
    Path(id): Path<String>,
) -> Response {
    let Some(viewer) = state.viewer_state(&id) else {
        return (StatusCode::NOT_FOUND, "session not found").into_response();
    };
    routes::statuses_for(&viewer).into_response()
}

async fn annotate_session(
    State(state): State<SessionsViewerState>,
    Path(id): Path<String>,
    Json(batch): Json<BatchInput>,
) -> Response {
    let Some(viewer) = state.viewer_state(&id) else {
        return (StatusCode::NOT_FOUND, "session not found").into_response();
    };
    match routes::annotate_for(&viewer, batch).await {
        Ok(body) => body.into_response(),
        Err(err) => err.into_response(),
    }
}

async fn session_text_boxes(
    State(state): State<SessionsViewerState>,
    Path((id, seq)): Path<(String, u64)>,
) -> Response {
    let Some(viewer) = state.viewer_state(&id) else {
        return (StatusCode::NOT_FOUND, "session not found").into_response();
    };
    text_routes::boxes_for(&viewer, seq).await
}

async fn list_recordings(State(state): State<SessionsViewerState>) -> Response {
    recording_routes::list_in(state.registry().recordings_root())
}

async fn recording_timeline(
    State(state): State<SessionsViewerState>,
    Path(name): Path<String>,
) -> Response {
    recording_routes::timeline_in(state.registry().recordings_root(), &name, |rec| {
        state.registry().is_recording_active(rec)
    })
}

async fn recording_frame(
    State(state): State<SessionsViewerState>,
    Path((name, index)): Path<(String, u32)>,
) -> Response {
    recording_routes::frame_in(state.registry().recordings_root(), &name, index)
}

async fn recording_checkpoint(
    State(state): State<SessionsViewerState>,
    Path((name, file)): Path<(String, String)>,
) -> Response {
    recording_routes::checkpoint_in(state.registry().recordings_root(), &name, &file)
}

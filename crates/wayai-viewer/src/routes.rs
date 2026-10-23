use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::middleware;
use axum::response::{Html, Response};
use axum::routing::get;
use wayai_core::CommandSink;

use crate::frame_feed::FrameFeed;
use crate::{host_guard, page};

/// The viewer's routes. With `loopback_only`, requests must name a loopback host.
/// Call from within a tokio runtime: it starts the frame capture task.
pub fn router(sink: Arc<dyn CommandSink>, loopback_only: bool) -> Router {
    let feed = FrameFeed::start(sink);
    let router = Router::new()
        .route("/view", get(Html(page::HTML)))
        .route("/view/ws", get(stream))
        .with_state(feed);
    if loopback_only {
        return router.layer(middleware::from_fn(host_guard::loopback_only));
    }
    router
}

async fn stream(upgrade: WebSocketUpgrade, State(feed): State<FrameFeed>) -> Response {
    upgrade.on_upgrade(move |socket| send_frames(socket, feed))
}

/// Sends the current frame, then every new one, until the viewer goes away.
async fn send_frames(mut socket: WebSocket, feed: FrameFeed) {
    let mut frames = feed.subscribe();
    loop {
        let frame = frames.borrow_and_update().clone();
        if !frame.is_empty()
            && socket
                .send(Message::Binary(frame.to_vec().into()))
                .await
                .is_err()
        {
            return;
        }
        if frames.changed().await.is_err() {
            return;
        }
    }
}

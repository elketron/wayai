//! Browser viewer: a page at `/view` that shows the wayai screen live, streamed over a
//! WebSocket at `/view/ws`. It shows exactly what agent screenshots show, agent cursor
//! included. A person can draw annotations over it and send them to the agent with
//! `POST /view/annotations`; they end up in a shared [`wayai_core::AnnotationStore`].
//! `GET /view/annotations` lists what was sent, with the agent's replies, for the page's
//! side panel.

mod annotation_input;
mod annotation_status;
mod frame;
mod frame_feed;
mod host_guard;
mod page;
mod recording_page;
mod recording_routes;
mod routes;
mod session_media;
mod sessions_routes;
mod sessions_state;
mod text_routes;
mod viewer_state;

pub use routes::router;
pub use sessions_routes::sessions_router;

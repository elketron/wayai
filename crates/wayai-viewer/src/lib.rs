//! Browser viewer: a page at `/view` that shows the wayai screen live, streamed over a
//! WebSocket at `/view/ws`. It shows exactly what agent screenshots show, agent cursor
//! included. A person can draw annotations over it and send them to the agent with
//! `POST /view/annotations`; they end up in a shared [`wayai_core::AnnotationStore`].

mod annotation_input;
mod encode;
mod frame;
mod frame_feed;
mod host_guard;
mod page;
mod routes;
mod viewer_state;

pub use routes::router;

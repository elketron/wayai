//! Browser viewer: a page at `/view` that shows the wayai screen live, streamed over a
//! WebSocket at `/view/ws`. It shows exactly what agent screenshots show, agent cursor
//! included. View-only for now; the human annotation overlay comes later.

mod encode;
mod frame_feed;
mod host_guard;
mod page;
mod routes;

pub use routes::router;

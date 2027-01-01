//! Browser viewer: a page at `/view` that shows the wayai screen live, streamed over a
//! WebSocket at `/view/ws`. It shows the agent cursor except during Drive, when the
//! browser supplies the cursor. A person can draw annotations and send them to the agent with
//! `POST /view/annotations`; they end up in a shared [`wayai_core::AnnotationStore`].
//! `GET /view/annotations` lists what was sent, with the agent's replies, for the page's
//! side panel.
//!
//! The person can also drive: with Drive on, the page sends the pointer, wheel and keys
//! over the same WebSocket (see [`drive_message`]) and they are injected into the app on the
//! compositor's pointer and keyboard. While any viewer drives, the agent's own input is
//! refused (see [`wayai_core::DriveControl`]); touch is never sent. Drive can be disabled
//! for the whole server, in which case the page has no Drive button and the server ignores
//! input messages. Annotation drawing and the laser pointer stay view-only: they are never
//! sent as input.
//!
//! With the same right as driving (not with `--no-drive`), though without Drive mode, the page
//! can ask for the visible app's resolution to fit the space it gives the screen (Fit and
//! Auto-fit, a `resize` message). Like `set_resolution`, a resize interrupts gestures
//! in the old coordinate system. The agent's next tool result gives the new size once.
//! Whatever the size, the page scales the picture to fill its stage at its aspect ratio.
//!
//! No page names a URL from the site root, so the viewer works behind a reverse proxy under
//! any path prefix. `GET /view?bare=1` serves a page with only the screen (see `page`).

mod annotation_input;
mod annotation_status;
mod browser_key;
mod drive_connection;
mod drive_message;
mod frame;
mod frame_feed;
mod held_input;
mod host_guard;
mod motion_coalescer;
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

//! Headless smithay compositor for wayai.
//!
//! Runs single-threaded on smithay's `calloop` event loop and owns all compositor state:
//! the virtual output, the Pixman renderer, the agent seat and the app stack. It receives
//! [`wayai_core::Command`]s over a channel and never sees MCP types.

mod apps;
mod client_state;
mod config;
mod cursor;
mod error;
mod event_loop;
mod geometry;
mod handle;
mod handlers;
mod input;
mod keyboard_focus;
mod loop_data;
mod loop_wiring;
mod output_renderer;
mod running;
mod spawn;
mod state;
mod window_stack;
mod x11_app;
mod x11_clients;
mod xwayland;

pub use config::CompositorConfig;
pub use error::CompositorError;
pub use handle::CompositorHandle;
pub use running::RunningCompositor;
pub use spawn::spawn;

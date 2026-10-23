//! Launched apps: their processes, logs and Wayland sockets.
//!
//! Every app gets its own Wayland socket, so each client (and any client its child
//! processes start) is tied to the app that launched it, without guessing from pids.

mod app;
mod app_registry;
pub mod commands;
mod exit_waiter;
mod log_buffer;
mod process;
mod process_event;
mod reporter;

pub use app::App;
pub use app_registry::AppRegistry;
pub use process::owner_of_pid;
pub use process_event::ProcessEvent;

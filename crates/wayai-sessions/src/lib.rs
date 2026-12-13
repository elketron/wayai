//! Multi-session compositor lifecycle: each MCP client gets its own Wayland compositor,
//! annotation store and recorder, with optional named reconnectable sessions and idle reaping.

mod config;
mod info;
mod lease;
mod meta;
mod registry;
mod session;

pub use config::SessionRegistryConfig;
pub use info::SessionInfo;
pub use lease::SessionLease;
pub use registry::SessionRegistry;
pub use session::Session;

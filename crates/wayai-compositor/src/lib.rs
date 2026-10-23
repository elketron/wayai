//! Headless smithay compositor for wayai.
//!
//! Runs single-threaded on smithay's `calloop` event loop and owns all compositor state:
//! the virtual output, the Pixman renderer, the agent seat and the app stack. It receives
//! commands from the MCP side over a channel and never sees MCP types.

//! Wayland client for wayai end-to-end tests.
//!
//! Will draw known patterns so tests can assert on screenshot pixels, and log every input
//! event it receives so tests can check that screenshot coordinates map 1:1 to input.

fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    tracing::warn!("test-client is not implemented yet");
}

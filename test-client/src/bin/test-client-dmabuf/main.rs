//! GPU twin of `test-client`: draws the same quadrant pattern into a dmabuf allocated with
//! GBM on the render node the compositor's linux-dmabuf feedback names, so tests can check
//! that GPU buffers reach the screen. Reports events on stdout like `test-client`.

mod dmabuf_client;
mod render_node;

use anyhow::{Context, Result};
use smithay_client_toolkit::reexports::client::Connection;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;

use crate::dmabuf_client::DmabufClient;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();

    let conn = Connection::connect_to_env().context("connect to WAYLAND_DISPLAY")?;
    let (globals, mut queue) = registry_queue_init(&conn).context("read Wayland globals")?;
    let mut client = DmabufClient::new(&globals, &queue.handle())?;
    while !client.should_exit() {
        queue.blocking_dispatch(&mut client)?;
    }
    Ok(())
}

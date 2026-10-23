//! Wayland client for wayai end-to-end tests.
//!
//! Draws the quadrant pattern from [`test_client::pattern`] at whatever size the compositor
//! configures, so tests can assert on screenshot pixels.
//!
//! Options ([`test_client::options`]) make it use the clipboard or animate.

mod a11y;
mod a11y_box;
mod a11y_node;
mod client;

use anyhow::{Context, Result};
use smithay_client_toolkit::reexports::client::Connection;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;

use test_client::event::{ClientEvent, emit};
use test_client::options;

use crate::client::TestClient;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();

    let conn = Connection::connect_to_env().context("connect to WAYLAND_DISPLAY")?;
    let (globals, mut queue) = registry_queue_init(&conn).context("read Wayland globals")?;
    let interfaces = globals.contents().clone_list();
    emit(&ClientEvent::Globals {
        interfaces: interfaces
            .into_iter()
            .map(|global| global.interface)
            .collect(),
    });
    let options = options::from_args()?;
    let publish_a11y = options.a11y;
    let mut client = TestClient::new(&globals, &queue.handle(), options)?;
    if publish_a11y {
        a11y::serve(client.size_handle())?;
    }

    while !client.should_exit() {
        queue.blocking_dispatch(&mut client)?;
    }
    Ok(())
}

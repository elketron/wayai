//! Wayland client for wayai end-to-end tests.
//!
//! Draws the quadrant pattern from [`test_client::pattern`] at whatever size the compositor
//! configures, so tests can assert on screenshot pixels.
//!
//! `--copy TEXT` puts TEXT on the clipboard once it has keyboard focus; `--paste` reads the
//! clipboard once it is offered one. Both report on stdout.

mod client;

use anyhow::{Context, Result};
use smithay_client_toolkit::reexports::client::Connection;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;

use test_client::clipboard::task_from_args;
use test_client::event::{ClientEvent, emit};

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
    let mut client = TestClient::new(&globals, &queue.handle(), task_from_args()?)?;

    while !client.should_exit() {
        queue.blocking_dispatch(&mut client)?;
    }
    Ok(())
}

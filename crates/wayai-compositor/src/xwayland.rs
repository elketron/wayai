//! Starting Xwayland and its window manager. Optional: without it, wayai runs Wayland-only.

use std::os::unix::net::UnixStream;
use std::process::Stdio;

use smithay::reexports::wayland_server::{Client, DisplayHandle};
use smithay::xwayland::{X11Wm, XWayland, XWaylandEvent};

use crate::state::State;
use crate::x11_clients::X11Clients;

/// Spawns Xwayland. Its display number is usable at once: X11 clients that connect before
/// it is ready simply wait.
pub fn start(state: &mut State, display: &DisplayHandle) {
    let no_env = std::iter::empty::<(String, String)>();
    let spawned = XWayland::spawn(
        display,
        None,
        no_env,
        true,
        Stdio::null(),
        Stdio::null(),
        |_| (),
    );
    let (xwayland, client) = match spawned {
        Ok(spawned) => spawned,
        Err(err) => {
            tracing::warn!(%err, "Xwayland could not start; X11 apps will not run");
            return;
        }
    };
    let display_number = xwayland.display_number();
    let inserted = state
        .loop_handle
        .insert_source(xwayland, move |event, (), data| match event {
            XWaylandEvent::Ready { x11_socket, .. } => {
                start_wm(&mut data.state, x11_socket, client.clone());
            }
            XWaylandEvent::Error => {
                tracing::warn!("Xwayland exited during startup; X11 apps will not run");
                data.state.x11_display = None;
            }
        });
    match inserted {
        Ok(_) => {
            tracing::info!(display = %format!(":{display_number}"), "Xwayland starting");
            state.x11_display = Some(display_number);
            state.x11_clients = Some(X11Clients::new(display_number));
        }
        Err(err) => tracing::warn!(%err, "could not watch Xwayland; X11 apps will not run"),
    }
}

fn start_wm(state: &mut State, x11_socket: UnixStream, client: Client) {
    match X11Wm::start_wm(state.loop_handle.clone(), x11_socket, client) {
        Ok(mut wm) => {
            tracing::info!("X11 window manager ready");
            // Selections Wayland apps set while Xwayland was starting.
            for (target, mime_types) in state.wayland_selections.owned() {
                if let Err(err) = wm.new_selection(target, Some(mime_types.clone())) {
                    tracing::warn!(%err, ?target, "could not pass a selection to X11 apps");
                }
            }
            state.xwm = Some(wm);
        }
        Err(err) => {
            tracing::warn!(%err, "X11 window manager failed; X11 apps will not run");
            state.x11_display = None;
        }
    }
}

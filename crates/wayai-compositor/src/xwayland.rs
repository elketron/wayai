//! Starting Xwayland and its window manager. Optional: without it, wayai runs Wayland-only.

use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::Stdio;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::{Client, DisplayHandle};
use smithay::xwayland::{X11Wm, XWayland, XWaylandEvent};

use crate::loop_data::LoopData;
use crate::state::State;
use crate::x11_clients::X11Clients;

/// Spawns Xwayland. Its display number is usable at once: X11 clients that connect before
/// it is ready simply wait.
pub fn start(state: &mut State, display: &DisplayHandle) {
    let spawned = on_free_display(|number| {
        XWayland::spawn(
            display,
            number,
            std::iter::empty::<(String, String)>(),
            true,
            Stdio::null(),
            Stdio::null(),
            |_| (),
        )
    });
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
                start_wm(data, x11_socket, client.clone());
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

/// Smithay tries :0 through :32 automatically. Keep using its lock and socket
/// setup for higher displays when several servers share the same machine.
fn on_free_display<T>(mut spawn: impl FnMut(Option<u32>) -> io::Result<T>) -> io::Result<T> {
    let mut result = spawn(None);
    for number in 33..=255 {
        if !matches!(&result, Err(err) if err.kind() == io::ErrorKind::AddrInUse) {
            break;
        }
        result = spawn(Some(number));
    }
    result
}

fn start_wm(data: &mut LoopData, x11_socket: UnixStream, client: Client) {
    let state = &mut data.state;
    let socket = match x11_socket.try_clone() {
        Ok(socket) => socket,
        Err(err) => {
            tracing::warn!(%err, "could not retain X11 socket for shutdown");
            state.x11_display = None;
            return;
        }
    };
    match X11Wm::start_wm(state.loop_handle.clone(), x11_socket, client) {
        Ok(mut wm) => {
            data.wm_socket = Some(socket);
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

/// Smithay 0.7's X11 event source holds a strong handle to its own calloop.
/// Shut down the socket and dispatch the final channel close so calloop removes
/// that source. Otherwise the loop retains Xwayland, its reader and every socket.
pub fn disconnect(event_loop: &mut EventLoop<'static, LoopData>, data: &mut LoopData) {
    let Some(socket) = data.wm_socket.as_ref() else {
        return;
    };
    let _ = socket.shutdown(Shutdown::Both);
    let deadline = Instant::now() + Duration::from_secs(1);
    while data.wm_socket.is_some() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            tracing::warn!("timed out draining X11 events during shutdown");
            break;
        };
        if let Err(err) = event_loop.dispatch(left, data) {
            tracing::warn!(%err, "could not drain X11 events during shutdown");
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_display_collisions_retry_above_smithays_range() {
        let mut tried = Vec::new();
        let error = on_free_display::<()>(|display| {
            tried.push(display);
            match display {
                None | Some(33) => Err(io::ErrorKind::AddrInUse.into()),
                _ => Err(io::ErrorKind::NotFound.into()),
            }
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(tried, [None, Some(33), Some(34)]);
    }
}

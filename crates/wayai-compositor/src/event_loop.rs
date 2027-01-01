//! Builds the calloop event loop and runs it until every [`crate::CompositorHandle`] is gone.

use std::ffi::OsString;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use smithay::reexports::calloop::channel::{self, Event, Sender};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction};
use smithay::reexports::wayland_server::backend::DisconnectReason;
use smithay::reexports::wayland_server::{BindError, Display};
use smithay::wayland::socket::ListeningSocketSource;
use wayai_core::Command;

use crate::apps::{self, ProcessEvent};
use crate::client_state::ClientState;
use crate::loop_data::LoopData;
use crate::loop_wiring::LoopWiring;
use crate::state::State;
use crate::xwayland;
use crate::{CompositorConfig, CompositorError};

/// How often the visible app gets frame callbacks.
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

pub type Ready = Result<(Sender<Command>, OsString, LoopSignal), CompositorError>;

/// Runs the compositor. Reports startup success or failure on `ready` exactly once.
pub fn run(config: &CompositorConfig, ready: &mpsc::Sender<Ready>) -> Result<(), CompositorError> {
    let mut event_loop = match EventLoop::<'static, LoopData>::try_new() {
        Ok(event_loop) => event_loop,
        Err(err) => return report(ready, CompositorError::EventLoop(err.to_string())),
    };
    let mut data = match setup(config, &event_loop) {
        Ok((data, sender, socket_name)) => {
            // The spawner only goes away if its thread died; nothing left to report to.
            let _ = ready.send(Ok((sender, socket_name, event_loop.get_signal())));
            data
        }
        Err(err) => return report(ready, err),
    };

    let result = event_loop
        .run(None, &mut data, |data| {
            if let Err(err) = data.display.flush_clients() {
                tracing::warn!(%err, "failed to flush Wayland clients");
            }
        })
        .map_err(|err| CompositorError::EventLoop(err.to_string()));
    data.stopping = true;
    crate::input::cancel(&mut data.state, wayai_core::CommandError::CompositorStopped);
    apps::commands::terminate_all(&data.state);
    xwayland::disconnect(&mut event_loop, &mut data);
    disconnect_clients(&mut data);
    result
}

/// Run the Wayland object destructors even when shutdown beat the last client
/// disconnect. Simply dropping the display can leave surfaces holding shared
/// memory buffers. No new requests are read from a killed client.
fn disconnect_clients(data: &mut LoopData) {
    let backend = data.display.backend();
    let handle = backend.handle();
    let mut clients = Vec::new();
    handle.with_all_clients(|id| clients.push(id));
    for client in clients {
        handle.kill_client(client.clone(), DisconnectReason::ConnectionClosed);
        // The disconnected socket reports a broken pipe; dispatch runs cleanup.
        let _ = backend.dispatch_single_client(&mut data.state, client);
    }
    // Smithay 0.7 selection devices can retain their seat after a client exits
    // without releasing them. Detach the keymap and any remaining input grabs.
    data.state.seat.remove_keyboard();
    data.state.seat.remove_pointer();
    data.state.seat.remove_touch();
}

/// Sends `err` to the spawner. A failed send means the spawner is gone, so there is no one
/// left to report to.
#[expect(
    clippy::unnecessary_wraps,
    reason = "keeps the early returns in `run` short"
)]
fn report(ready: &mpsc::Sender<Ready>, err: CompositorError) -> Result<(), CompositorError> {
    let _ = ready.send(Err(err));
    Ok(())
}

fn setup(
    config: &CompositorConfig,
    event_loop: &EventLoop<'static, LoopData>,
) -> Result<(LoopData, Sender<Command>, OsString), CompositorError> {
    let mut display =
        Display::<State>::new().map_err(|err| CompositorError::Display(err.to_string()))?;
    let handle = event_loop.handle();
    let socket_name = insert_socket(&handle, config.socket_name.as_deref())?;
    insert_display(&handle, &mut display)?;
    let sender = insert_commands(&handle)?;
    insert_frame_timer(&handle)?;
    let process_events = insert_process_events(&handle)?;

    let wiring = LoopWiring {
        handle,
        signal: event_loop.get_signal(),
        process_events,
        socket_name: socket_name.clone(),
    };
    let mut state = State::new(
        &display.handle(),
        wiring,
        config.resolution,
        &config.renderer,
    )?;
    state.app_env.clone_from(&config.app_env);
    if config.xwayland {
        xwayland::start(&mut state, &display.handle());
    }

    tracing::info!(socket = ?socket_name, resolution = %config.resolution, "compositor ready");
    let data = LoopData {
        state,
        display,
        wm_socket: None,
        stopping: false,
    };
    Ok((data, sender, socket_name))
}

/// Smithay's `new_auto` shares wayland-1 through wayland-32 with the desktop and
/// every other server. Give each compositor its own name, even after a session closes.
fn session_socket() -> Result<ListeningSocketSource, BindError> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let pid = std::process::id();
    // A caller can also bind an explicit name. Skip collisions, but propagate I/O errors.
    for _ in 0..32 {
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        match ListeningSocketSource::with_name(&format!("wayai-{pid}-{sequence}")) {
            Err(BindError::AlreadyInUse) => {}
            result => return result,
        }
    }
    Err(BindError::AlreadyInUse)
}

fn insert_socket(
    handle: &LoopHandle<'static, LoopData>,
    name: Option<&str>,
) -> Result<OsString, CompositorError> {
    let source = match name {
        Some(name) => ListeningSocketSource::with_name(name)?,
        None => session_socket()?,
    };
    let socket_name = source.socket_name().to_owned();
    handle
        .insert_source(source, |stream, (), data| {
            let client = Arc::new(ClientState::default());
            if let Err(err) = data.display.handle().insert_client(stream, client) {
                tracing::warn!(%err, "failed to accept Wayland client");
            }
        })
        .map_err(|err| CompositorError::EventLoop(err.to_string()))?;
    Ok(socket_name)
}

fn insert_display(
    handle: &LoopHandle<'static, LoopData>,
    display: &mut Display<State>,
) -> Result<(), CompositorError> {
    let fd = display
        .backend()
        .poll_fd()
        .try_clone_to_owned()
        .map_err(|err| CompositorError::Display(err.to_string()))?;
    handle
        .insert_source(
            Generic::new(fd, Interest::READ, Mode::Level),
            |_, _, data| {
                if let Err(err) = data.display.dispatch_clients(&mut data.state) {
                    tracing::warn!(%err, "failed to dispatch Wayland clients");
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|err| CompositorError::EventLoop(err.to_string()))?;
    Ok(())
}

fn insert_commands(
    handle: &LoopHandle<'static, LoopData>,
) -> Result<Sender<Command>, CompositorError> {
    let (sender, commands) = channel::channel();
    handle
        .insert_source(commands, |event, (), data| match event {
            Event::Msg(command) if !data.stopping => data.state.handle_command(command),
            Event::Msg(_) => {}
            Event::Closed => data.state.stop(),
        })
        .map_err(|err| CompositorError::EventLoop(err.to_string()))?;
    Ok(sender)
}

fn insert_process_events(
    handle: &LoopHandle<'static, LoopData>,
) -> Result<Sender<ProcessEvent>, CompositorError> {
    let (sender, events) = channel::channel();
    handle
        .insert_source(events, |event, (), data| {
            if !data.stopping
                && let Event::Msg(event) = event
            {
                apps::commands::on_process_event(&mut data.state, event);
            }
        })
        .map_err(|err| CompositorError::EventLoop(err.to_string()))?;
    Ok(sender)
}

fn insert_frame_timer(handle: &LoopHandle<'static, LoopData>) -> Result<(), CompositorError> {
    handle
        .insert_source(Timer::from_duration(FRAME_INTERVAL), |_, (), data| {
            data.state.send_frames();
            TimeoutAction::ToDuration(FRAME_INTERVAL)
        })
        .map_err(|err| CompositorError::EventLoop(err.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_sockets_do_not_exhaust_the_desktop_socket_range() {
        let sockets: Vec<_> = (0..33).map(|_| session_socket().unwrap()).collect();
        let names: std::collections::HashSet<_> = sockets
            .iter()
            .map(ListeningSocketSource::socket_name)
            .collect();
        assert_eq!(names.len(), sockets.len());
        assert!(
            names
                .iter()
                .all(|n| n.as_encoded_bytes().starts_with(b"wayai-"))
        );
    }
}

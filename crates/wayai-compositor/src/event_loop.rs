//! Builds the calloop event loop and runs it until every [`crate::CompositorHandle`] is gone.

use std::ffi::OsString;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use smithay::reexports::calloop::channel::{self, Event, Sender};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction};
use smithay::reexports::wayland_server::Display;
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
    apps::commands::terminate_all(&data.state);
    result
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
    Ok((LoopData { state, display }, sender, socket_name))
}

fn insert_socket(
    handle: &LoopHandle<'static, LoopData>,
    name: Option<&str>,
) -> Result<OsString, CompositorError> {
    let source = match name {
        Some(name) => ListeningSocketSource::with_name(name)?,
        None => ListeningSocketSource::new_auto()?,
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
            Event::Msg(command) => data.state.handle_command(command),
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
            if let Event::Msg(event) = event {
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

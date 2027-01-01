//! The app commands, run on the event loop with full access to compositor state.

use std::ffi::OsString;
use std::sync::Arc;
use std::time::Duration;

use rustix::process::Signal;
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::wayland::socket::ListeningSocketSource;
use wayai_core::{AppId, AppInfo, AppLogs, CommandError, LaunchSpec, Reply, RuntimeResolution};

use super::app::App;
use super::exit_waiter::{ExitWaiter, StopState};
use super::process;
use super::process_event::{ProcessEvent, ProcessEventKind};
use crate::client_state::ClientState;
use crate::state::State;
use crate::window_stack;

/// Soft cap on apps running at once.
pub const MAX_RUNNING_APPS: usize = 16;
/// How long a killed app gets to exit after SIGTERM before it gets SIGKILL.
const KILL_GRACE: Duration = Duration::from_secs(2);

pub fn launch(state: &mut State, spec: LaunchSpec) -> Result<AppInfo, CommandError> {
    if state.apps.running_count() >= MAX_RUNNING_APPS {
        return Err(CommandError::TooManyApps {
            max: MAX_RUNNING_APPS,
        });
    }
    let id = state.apps.allocate_id();
    let spawn_failed = |reason: String| CommandError::SpawnFailed {
        command: spec.command.clone(),
        reason,
    };
    let (socket, token) = open_app_socket(state, id).map_err(spawn_failed)?;
    let pid = match process::spawn(
        &spec,
        &socket,
        state.x11_display,
        &state.app_env,
        id,
        0,
        &state.process_events,
    ) {
        Ok(pid) => pid,
        Err(err) => {
            state.loop_handle.remove(token);
            return Err(spawn_failed(err.to_string()));
        }
    };
    tracing::info!(%id, pid, command = %spec.command, "launched app");
    let resolution = spec.resolution.unwrap_or(state.default_resolution);
    let background = spec.background;
    let app = App::started(id, spec, resolution, socket, token, pid);
    state.apps.insert(app);
    if !background {
        state.arriving = Some(id);
        state.sync_output_resolution();
    }
    info(state, id)
}

/// Running apps only; exited apps stay reachable by id through `logs` and `restart`.
pub fn list(state: &State) -> Vec<AppInfo> {
    state
        .apps
        .running()
        .filter_map(|app| info(state, app.id()).ok())
        .collect()
}

pub fn logs(state: &State, id: AppId, lines: Option<usize>) -> Result<AppLogs, CommandError> {
    let app = state.apps.get(id).ok_or(CommandError::UnknownApp(id))?;
    Ok(app.logs(lines))
}

/// Brings the app's windows to the top and makes it a normal foreground app.
pub fn switch_to(state: &mut State, id: AppId) -> Result<AppInfo, CommandError> {
    let app = state.apps.get_mut(id).ok_or(CommandError::UnknownApp(id))?;
    if !app.is_running() {
        return Err(CommandError::AppNotRunning(id));
    }
    if !state.windows.raise_app(id) {
        return Err(CommandError::AppHasNoWindow(id));
    }
    app.bring_to_front();
    state.arriving = None;
    state.show_visible();
    info(state, id)
}

/// Gives a running app a new resolution: `id`, or the app the screen is sized for now. Its
/// windows are configured to the new size as if it had been launched at it, and the output
/// follows at once if the app is on screen.
pub fn set_resolution(
    state: &mut State,
    id: Option<AppId>,
    resolution: RuntimeResolution,
) -> Result<AppInfo, CommandError> {
    let id = id
        .or_else(|| state.screen_app())
        .ok_or(CommandError::NoVisibleApp)?;
    let app = state.apps.get_mut(id).ok_or(CommandError::UnknownApp(id))?;
    if !app.is_running() {
        return Err(CommandError::AppNotRunning(id));
    }
    app.set_resolution(resolution.get());
    tracing::info!(%id, %resolution, "app resized");
    state.fit_app_windows(id);
    state.sync_output_resolution();
    info(state, id)
}

pub fn kill(state: &mut State, id: AppId, reply: Reply<AppInfo>) {
    stop_then(state, id, ExitWaiter::Kill(reply));
}

pub fn restart(state: &mut State, id: AppId, reply: Reply<AppInfo>) {
    stop_then(state, id, ExitWaiter::Restart(reply));
}

/// Applies output and exits reported by an app's process threads.
pub fn on_process_event(state: &mut State, event: ProcessEvent) {
    let Some(app) = state.apps.get_mut(event.app) else {
        return;
    };
    if event.run != app.run() {
        return;
    }
    match event.kind {
        ProcessEventKind::Stdout(chunk) => app.stdout_mut().push(&chunk),
        ProcessEventKind::Stderr(chunk) => app.stderr_mut().push(&chunk),
        ProcessEventKind::Exited(status) => {
            tracing::info!(id = %event.app, ?status, "app exited");
            // The leader was reaped. Keep its run and the escalation timer alive
            // until the remaining children have had their grace period.
            if matches!(app.stop, StopState::Terminating) && process::group_exists(app.pid()) {
                app.stop = StopState::LeaderExited(status);
                return;
            }
            let waiters = app.exited(status);
            finish_waiters(state, event.app, waiters);
            forget_if_exited(state, event.app);
        }
    }
}

/// The loop has stopped, so its escalation timers can no longer fire.
pub fn terminate_all(state: &State) {
    let groups = state.apps.running().filter_map(active_group).collect();
    process::terminate_groups(groups, KILL_GRACE);
}

fn active_group(app: &App) -> Option<u32> {
    let pid = app.pid();
    // A reaped leader's pid cannot be reused until its old group is gone.
    if matches!(app.stop, StopState::LeaderExited(_))
        && std::path::Path::new(&format!("/proc/{pid}")).exists()
    {
        return None;
    }
    process::group_exists(pid).then_some(pid)
}

/// Queues `waiter` until the app has exited, stopping it first if it is running.
fn stop_then(state: &mut State, id: AppId, waiter: ExitWaiter) {
    let Some(app) = state.apps.get_mut(id) else {
        reply_to(waiter, Err(CommandError::UnknownApp(id)));
        return;
    };
    if !app.is_running() {
        finish_waiters(state, id, vec![waiter]);
        return;
    }
    app.wait_for_exit(waiter);
    if !matches!(app.stop, StopState::Running) {
        return;
    }
    app.stop = StopState::Terminating;
    let (pid, run) = (app.pid(), app.run());
    process::signal(pid, Signal::TERM);

    let timer = Timer::from_duration(KILL_GRACE);
    let inserted = state.loop_handle.insert_source(timer, move |_, (), data| {
        if !data.stopping {
            escalate(&mut data.state, id, run);
        }
        TimeoutAction::Drop
    });
    if let Err(err) = inserted {
        tracing::warn!(%err, "could not schedule SIGKILL; sending it now");
        escalate(state, id, run);
    }
}

fn escalate(state: &mut State, id: AppId, run: u32) {
    let Some(app) = state.apps.get_mut(id) else {
        return;
    };
    if app.run() != run || !app.is_running() {
        return;
    }
    if let Some(pid) = active_group(app) {
        tracing::warn!(%id, "app process group ignored SIGTERM, sending SIGKILL");
        process::signal(pid, Signal::KILL);
    }
    let stop = std::mem::replace(&mut app.stop, StopState::Escalated);
    if let StopState::LeaderExited(status) = stop {
        let waiters = app.exited(status);
        finish_waiters(state, id, waiters);
        forget_if_exited(state, id);
    }
}

/// Answers everyone waiting for the app's exit. If any of them asked for a restart, the app
/// is started once more and every restart waiter gets the new run.
fn finish_waiters(state: &mut State, id: AppId, waiters: Vec<ExitWaiter>) {
    let stopped = info(state, id);
    let wants_restart = waiters.iter().any(|w| matches!(w, ExitWaiter::Restart(_)));
    let restarted = wants_restart.then(|| respawn(state, id));
    for waiter in waiters {
        let result = match &waiter {
            ExitWaiter::Kill(_) => stopped.clone(),
            ExitWaiter::Restart(_) => restarted.clone().unwrap_or_else(|| stopped.clone()),
        };
        reply_to(waiter, result);
    }
}

fn respawn(state: &mut State, id: AppId) -> Result<AppInfo, CommandError> {
    let x11_display = state.x11_display;
    let app = state.apps.get_mut(id).ok_or(CommandError::UnknownApp(id))?;
    let run = app.run() + 1;
    let events = &state.process_events;
    let session_env = &state.app_env;
    let pid = process::spawn(
        app.spec(),
        app.socket(),
        x11_display,
        session_env,
        id,
        run,
        events,
    )
    .map_err(|err| CommandError::SpawnFailed {
        command: app.spec().command.clone(),
        reason: err.to_string(),
    })?;
    app.restarted(pid);
    let background = app.is_background();
    state.apps.record_restart(id);
    if !background {
        state.arriving = Some(id);
        state.sync_output_resolution();
    }
    tracing::info!(%id, pid, "restarted app");
    info(state, id)
}

/// Keeps the exited app's logs readable, forgetting the oldest exited apps beyond the limit.
/// A restart requested while it was stopping may already have revived it.
fn forget_if_exited(state: &mut State, id: AppId) {
    if state.apps.get(id).is_none_or(App::is_running) {
        return;
    }
    if state.arriving == Some(id) {
        state.arriving = None;
        state.sync_output_resolution();
    }
    for old in state.apps.record_exit(id) {
        tracing::debug!(id = %old.id(), "forgetting exited app");
        state.loop_handle.remove(old.socket_token());
    }
}

fn reply_to(waiter: ExitWaiter, result: Result<AppInfo, CommandError>) {
    let reply = match waiter {
        ExitWaiter::Kill(reply) | ExitWaiter::Restart(reply) => reply,
    };
    // The requester may have given up waiting.
    let _ = reply.send(result);
}

fn info(state: &State, id: AppId) -> Result<AppInfo, CommandError> {
    let app = state.apps.get(id).ok_or(CommandError::UnknownApp(id))?;
    let window = state.windows.topmost_of_app(id);
    let visible = state
        .windows
        .visible()
        .and_then(window_stack::app_of)
        .is_some_and(|visible| visible == id);
    Ok(AppInfo {
        id,
        command: app.command_line(),
        pid: app.pid(),
        status: app.status(),
        resolution: app.resolution(),
        visible,
        title: window.and_then(window_stack::title_of),
        size: window.and_then(window_stack::size_of),
    })
}

/// Opens the app's own Wayland socket, next to the main one. Clients connecting through it
/// belong to the app.
fn open_app_socket(state: &State, id: AppId) -> Result<(OsString, RegistrationToken), String> {
    let mut name = state.socket_name.clone();
    name.push(format!("-app{id}"));
    let name_str = name.to_str().ok_or("socket name is not UTF-8")?;
    let source = ListeningSocketSource::with_name(name_str).map_err(|err| err.to_string())?;
    let token = state
        .loop_handle
        .insert_source(source, move |stream, (), data| {
            let client = Arc::new(ClientState::for_app(id));
            if let Err(err) = data.display.handle().insert_client(stream, client) {
                tracing::warn!(%err, %id, "failed to accept app client");
            }
        })
        .map_err(|err| err.to_string())?;
    Ok((name, token))
}

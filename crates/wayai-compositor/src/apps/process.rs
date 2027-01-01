//! Spawning and signalling app processes. Each app gets three helper threads: one per output
//! stream and one waiting for the exit. They report to the event loop as [`ProcessEvent`]s.

use std::ffi::OsStr;
use std::io::{self, Read};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};
use smithay::reexports::calloop::channel::Sender;
use wayai_core::{AppId, AppStatus, LaunchSpec};

use super::AppRegistry;
use super::app::App;
use super::process_event::{ProcessEvent, ProcessEventKind};
use super::reporter::Reporter;

/// Set for every app so toolkits prefer Wayland, falling back to X11 (through Xwayland)
/// when an app lacks Wayland support, like the Android emulator's bundled Qt. The host's
/// `DISPLAY` is always replaced, by Xwayland's or by nothing, so no app can reach the host's
/// X server. The app's own `env` is applied after these and wins.
const WAYLAND_DEFAULTS: [(&str, &str); 6] = [
    ("XDG_SESSION_TYPE", "wayland"),
    ("GDK_BACKEND", "wayland,x11"),
    ("QT_QPA_PLATFORM", "wayland;xcb"),
    ("SDL_VIDEODRIVER", "wayland,x11"),
    ("MOZ_ENABLE_WAYLAND", "1"),
    ("ELECTRON_OZONE_PLATFORM_HINT", "wayland"),
];
/// How long to keep reading output after the process exits; a grandchild holding the pipe
/// open must not delay the exit forever.
const OUTPUT_GRACE: Duration = Duration::from_millis(500);
const READ_CHUNK: usize = 8192;

/// Starts `spec` in its own process group, connected to the Wayland `socket` and, if
/// Xwayland runs, to X display `:x11_display`. `session_env` (e.g. the accessibility bus)
/// comes after wayai's defaults and before the spec's own variables. Returns the pid.
pub fn spawn(
    spec: &LaunchSpec,
    socket: &OsStr,
    x11_display: Option<u32>,
    session_env: &[(String, String)],
    app: AppId,
    run: u32,
    events: &Sender<ProcessEvent>,
) -> io::Result<u32> {
    let mut command = Command::new(&spec.command);
    command
        .args(&spec.args)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .envs(WAYLAND_DEFAULTS)
        .env("WAYLAND_DISPLAY", socket)
        .envs(session_env.iter().map(|(key, value)| (key, value)))
        .envs(spec.env.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    if let Some(display) = x11_display {
        command.env("DISPLAY", format!(":{display}"));
    }
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }

    let mut child = command.spawn()?;
    let pid = child.id();
    let reporter = Reporter::new(events.clone(), app, run);
    let (done_tx, done_rx) = mpsc::channel();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let threads = spawn_reader(stdout, ProcessEventKind::Stdout, &reporter, &done_tx)
        .and_then(|()| spawn_reader(stderr, ProcessEventKind::Stderr, &reporter, &done_tx))
        .and_then(|()| spawn_waiter(child, done_rx, reporter));
    if let Err(err) = threads {
        signal(pid, Signal::KILL);
        return Err(err);
    }
    Ok(pid)
}

/// Sends `sig` to the app's whole process group. A group that is already gone is fine.
pub fn signal(pid: u32, sig: Signal) {
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return;
    };
    if let Err(err) = kill_process_group(pid, sig) {
        tracing::debug!(%err, ?pid, "could not signal process group");
    }
}

pub fn group_exists(pid: u32) -> bool {
    i32::try_from(pid)
        .ok()
        .and_then(Pid::from_raw)
        .is_some_and(|group| test_kill_process_group(group).is_ok())
}

/// Give all groups the same grace period in parallel before forcing survivors out.
pub fn terminate_groups(mut groups: Vec<u32>, grace: Duration) {
    for &pid in &groups {
        signal(pid, Signal::TERM);
    }
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        groups.retain(|&pid| group_exists(pid));
        if groups.is_empty() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    for pid in groups {
        signal(pid, Signal::KILL);
    }
}

fn spawn_waiter(child: Child, done: mpsc::Receiver<()>, reporter: Reporter) -> io::Result<()> {
    thread::Builder::new()
        .name(format!("app-{}-wait", reporter.app()))
        .spawn(move || wait_and_report(child, &done, &reporter))
        .map(drop)
}

fn wait_and_report(mut child: Child, done: &mpsc::Receiver<()>, reporter: &Reporter) {
    let status = child.wait();
    // Give both readers a moment to deliver the last output, e.g. a crash trace.
    let _ = done
        .recv_timeout(OUTPUT_GRACE)
        .and_then(|()| done.recv_timeout(OUTPUT_GRACE));
    let status = status.map_or(
        AppStatus::Exited {
            code: None,
            signal: None,
        },
        app_status,
    );
    reporter.send(ProcessEventKind::Exited(status));
}

fn spawn_reader(
    stream: Option<impl Read + Send + 'static>,
    kind: fn(Vec<u8>) -> ProcessEventKind,
    reporter: &Reporter,
    done: &mpsc::Sender<()>,
) -> io::Result<()> {
    let Some(stream) = stream else {
        return Ok(());
    };
    let reporter = reporter.clone();
    let done = done.clone();
    thread::Builder::new()
        .name(format!("app-{}-output", reporter.app()))
        .spawn(move || {
            pump(stream, kind, &reporter);
            let _ = done.send(());
        })
        .map(drop)
}

/// Forwards everything read from `stream` until EOF or a read error.
fn pump(mut stream: impl Read, kind: fn(Vec<u8>) -> ProcessEventKind, reporter: &Reporter) {
    let mut buffer = [0; READ_CHUNK];
    loop {
        let read = match stream.read(&mut buffer) {
            Ok(0) => return,
            Ok(read) => read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        reporter.send(kind(buffer[..read].to_vec()));
    }
}

fn app_status(status: ExitStatus) -> AppStatus {
    AppStatus::Exited {
        code: status.code(),
        signal: status.signal(),
    }
}

/// The running app whose process group `pid` is in. Apps start their own group, which their
/// children inherit, so this finds windows opened by an app's descendants too.
pub fn owner_of_pid(apps: &AppRegistry, pid: u32) -> Option<AppId> {
    let group = process_group(pid)?;
    apps.running().find(|app| app.pid() == group).map(App::id)
}

/// The process group of `pid`, from `/proc/<pid>/stat`.
fn process_group(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Fields after the parenthesised command name: state, ppid, pgrp, ...
    let after_name = &stat[stat.rfind(')')? + 1..];
    after_name.split_whitespace().nth(2)?.parse().ok()
}

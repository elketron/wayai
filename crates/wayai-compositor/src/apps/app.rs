use std::ffi::{OsStr, OsString};
use std::time::Instant;

use smithay::reexports::calloop::RegistrationToken;
use wayai_core::{AppId, AppLogs, AppStatus, LaunchSpec, Resolution};

use super::exit_waiter::{ExitWaiter, StopState};
use super::log_buffer::LogBuffer;
use crate::frame_log::FrameLog;

/// One launched app. Kept after it exits, so its logs and exit code survive.
#[derive(Debug)]
pub struct App {
    id: AppId,
    spec: LaunchSpec,
    /// The output size while the app is visible.
    resolution: Resolution,
    /// Launched in the background and not switched to since: its windows go to the
    /// bottom of the stack.
    background: bool,
    /// `WAYLAND_DISPLAY` for this app's socket.
    socket: OsString,
    /// The socket's event source, removed when the app is forgotten.
    socket_token: RegistrationToken,
    run: u32,
    pid: u32,
    status: AppStatus,
    stdout: LogBuffer,
    stderr: LogBuffer,
    waiters: Vec<ExitWaiter>,
    pub(super) stop: StopState,
    /// The frames this run committed.
    frames: FrameLog,
}

impl App {
    pub fn started(
        id: AppId,
        spec: LaunchSpec,
        resolution: Resolution,
        socket: OsString,
        socket_token: RegistrationToken,
        pid: u32,
    ) -> Self {
        Self {
            id,
            background: spec.background,
            spec,
            resolution,
            socket,
            socket_token,
            run: 0,
            pid,
            status: AppStatus::Running,
            stdout: LogBuffer::default(),
            stderr: LogBuffer::default(),
            waiters: Vec::new(),
            stop: StopState::Running,
            frames: FrameLog::new(Instant::now()),
        }
    }

    pub fn id(&self) -> AppId {
        self.id
    }

    pub fn spec(&self) -> &LaunchSpec {
        &self.spec
    }

    pub fn is_background(&self) -> bool {
        self.background
    }

    /// The app has been switched to; its windows now come up on top like any other.
    pub fn bring_to_front(&mut self) {
        self.background = false;
    }

    pub fn resolution(&self) -> Resolution {
        self.resolution
    }

    /// Gives the app a new output size; also what a restart keeps.
    pub fn set_resolution(&mut self, resolution: Resolution) {
        self.resolution = resolution;
    }

    pub fn socket(&self) -> &OsStr {
        &self.socket
    }

    pub fn socket_token(&self) -> RegistrationToken {
        self.socket_token
    }

    pub fn run(&self) -> u32 {
        self.run
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn status(&self) -> AppStatus {
        self.status
    }

    pub fn is_running(&self) -> bool {
        self.status == AppStatus::Running
    }

    /// The command line, shell-style, for display.
    pub fn command_line(&self) -> String {
        std::iter::once(&self.spec.command)
            .chain(&self.spec.args)
            .map(|part| quote(part))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn stdout_mut(&mut self) -> &mut LogBuffer {
        &mut self.stdout
    }

    pub fn stderr_mut(&mut self) -> &mut LogBuffer {
        &mut self.stderr
    }

    pub fn logs(&self, lines: Option<usize>) -> AppLogs {
        AppLogs {
            id: self.id,
            status: self.status,
            stdout: self.stdout.tail(lines),
            stderr: self.stderr.tail(lines),
            truncated: self.stdout.truncated() || self.stderr.truncated(),
        }
    }

    pub fn wait_for_exit(&mut self, waiter: ExitWaiter) {
        self.waiters.push(waiter);
    }

    /// Records the exit and hands back everyone who was waiting for it.
    pub fn exited(&mut self, status: AppStatus) -> Vec<ExitWaiter> {
        self.status = status;
        std::mem::take(&mut self.waiters)
    }

    pub fn frames(&self) -> &FrameLog {
        &self.frames
    }

    pub fn frames_mut(&mut self) -> &mut FrameLog {
        &mut self.frames
    }

    /// Starts a new run with fresh logs and frame telemetry.
    pub fn restarted(&mut self, pid: u32) {
        self.frames = FrameLog::new(Instant::now());
        self.run += 1;
        self.pid = pid;
        self.status = AppStatus::Running;
        self.stop = StopState::Running;
        self.stdout = LogBuffer::default();
        self.stderr = LogBuffer::default();
    }
}

fn quote(part: &str) -> String {
    let plain = !part.is_empty()
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c));
    if plain {
        return part.to_owned();
    }
    format!("'{}'", part.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_only_when_needed() {
        assert_eq!(quote("-c"), "-c");
        assert_eq!(quote("echo 'hi' there"), r"'echo '\''hi'\'' there'");
        assert_eq!(quote(""), "''");
    }
}

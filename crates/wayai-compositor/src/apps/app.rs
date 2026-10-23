use std::ffi::{OsStr, OsString};

use wayai_core::{AppId, AppLogs, AppStatus, LaunchSpec};

use super::exit_waiter::ExitWaiter;
use super::log_buffer::LogBuffer;

/// One launched app. Kept after it exits, so its logs and exit code survive.
#[derive(Debug)]
pub struct App {
    id: AppId,
    spec: LaunchSpec,
    /// `WAYLAND_DISPLAY` for this app's socket.
    socket: OsString,
    run: u32,
    pid: u32,
    status: AppStatus,
    stdout: LogBuffer,
    stderr: LogBuffer,
    waiters: Vec<ExitWaiter>,
}

impl App {
    pub fn started(id: AppId, spec: LaunchSpec, socket: OsString, pid: u32) -> Self {
        Self {
            id,
            spec,
            socket,
            run: 0,
            pid,
            status: AppStatus::Running,
            stdout: LogBuffer::default(),
            stderr: LogBuffer::default(),
            waiters: Vec::new(),
        }
    }

    pub fn id(&self) -> AppId {
        self.id
    }

    pub fn spec(&self) -> &LaunchSpec {
        &self.spec
    }

    pub fn socket(&self) -> &OsStr {
        &self.socket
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

    /// Starts a new run with fresh logs.
    pub fn restarted(&mut self, pid: u32) {
        self.run += 1;
        self.pid = pid;
        self.status = AppStatus::Running;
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
    fn command_line_quotes_only_when_needed() {
        let spec = LaunchSpec {
            command: "sh".into(),
            args: vec!["-c".into(), "echo 'hi' there".into()],
            env: Vec::new(),
            cwd: None,
        };
        let app = App::started(AppId::new(1), spec, "wayland-1-app1".into(), 42);
        assert_eq!(app.command_line(), r"sh -c 'echo '\''hi'\'' there'");
    }
}

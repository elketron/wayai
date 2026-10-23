use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Instant;

use test_client::event::ClientEvent;

use super::TIMEOUT;

/// A running `test-client` and the events it reports. Killed when dropped.
pub struct ClientProcess {
    child: Child,
    events: Receiver<ClientEvent>,
}

impl ClientProcess {
    pub fn launch(socket_name: &OsStr) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_test-client"))
            .env("WAYLAND_DISPLAY", socket_name)
            .stdout(Stdio::piped())
            .spawn()
            .expect("test-client binary is built by cargo for this test");
        let stdout = child.stdout.take().expect("stdout was piped");
        let (sender, events) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let event = serde_json::from_str(&line).expect("test-client writes valid events");
                if sender.send(event).is_err() {
                    return;
                }
            }
        });
        Self { child, events }
    }

    /// Returns every event up to and including the first one matching `wanted`.
    pub fn events_until(&self, wanted: impl Fn(&ClientEvent) -> bool) -> Vec<ClientEvent> {
        let deadline = Instant::now() + TIMEOUT;
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(event) = self.events.recv_timeout(left) else {
                panic!("expected event never arrived; saw {seen:#?}");
            };
            let done = wanted(&event);
            seen.push(event);
            if done {
                return seen;
            }
        }
    }

    /// Waits for the first event matching `wanted` and returns it.
    pub fn wait_for(&self, wanted: impl Fn(&ClientEvent) -> bool) -> ClientEvent {
        self.events_until(wanted)
            .pop()
            .expect("events_until returns at least the matching event")
    }

    /// Waits until the pattern is drawn and the keyboard is focused.
    pub fn wait_until_ready(&self) {
        self.wait_for(|e| matches!(e, ClientEvent::Drew { .. }));
        self.wait_for(|e| matches!(e, ClientEvent::KeyboardEnter));
    }
}

impl Drop for ClientProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

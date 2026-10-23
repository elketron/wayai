//! Helpers for end-to-end tests: a real compositor plus the real `test-client`.

#![allow(dead_code, reason = "each test binary uses a different subset")]

mod client_process;

use std::thread;
use std::time::{Duration, Instant};

pub use client_process::ClientProcess;
use wayai_compositor::{CompositorConfig, CompositorHandle, RunningCompositor};
use wayai_core::{Command, CommandError, InputAction, Resolution, Screenshot, request_blocking};

pub const TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(20);

pub fn compositor(width: u32, height: u32) -> RunningCompositor {
    wayai_compositor::spawn(CompositorConfig {
        resolution: Resolution::new(width, height).expect("test resolutions are in range"),
        socket_name: None,
    })
    .expect("compositor starts")
}

pub fn screenshot(handle: &CompositorHandle) -> Screenshot {
    request_blocking(handle, Command::Screenshot).expect("screenshot succeeds")
}

pub fn input(handle: &CompositorHandle, action: InputAction) -> Result<(), CommandError> {
    request_blocking(handle, |reply| Command::Input(action, reply))
}

/// Takes screenshots until `ready` accepts one, or panics after a timeout.
pub fn wait_for_screenshot(
    handle: &CompositorHandle,
    ready: impl Fn(&Screenshot) -> bool,
) -> Screenshot {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let shot = screenshot(handle);
        if ready(&shot) {
            return shot;
        }
        assert!(
            Instant::now() < deadline,
            "screenshot never became ready; top-left pixel is {:?}",
            shot.pixel(0, 0)
        );
        thread::sleep(POLL_INTERVAL);
    }
}

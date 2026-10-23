//! Helpers for end-to-end tests: a real compositor plus real Wayland clients.

mod child_guard;

use std::ffi::OsStr;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub use child_guard::ChildGuard;
use wayai_compositor::CompositorHandle;
use wayai_core::{Command as CompositorCommand, Screenshot, request_blocking};

const POLL_INTERVAL: Duration = Duration::from_millis(20);
const TIMEOUT: Duration = Duration::from_secs(10);

/// Starts the `test-client` binary connected to the compositor at `socket_name`.
pub fn launch_test_client(socket_name: &OsStr) -> ChildGuard {
    let child = Command::new(env!("CARGO_BIN_EXE_test-client"))
        .env("WAYLAND_DISPLAY", socket_name)
        .stdout(Stdio::null())
        .spawn()
        .expect("test-client binary is built by cargo for this test");
    ChildGuard::new(child)
}

pub fn screenshot(handle: &CompositorHandle) -> Screenshot {
    request_blocking(handle, CompositorCommand::Screenshot).expect("screenshot succeeds")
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

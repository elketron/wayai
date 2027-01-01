//! Keep the process-wide file descriptor check isolated from other compositor tests.

mod support;

use std::time::{Duration, Instant};

fn shared_buffers() -> Vec<std::path::PathBuf> {
    std::fs::read_dir("/proc/self/fd")
        .expect("Linux exposes this test process's open file descriptors")
        .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
        .filter(|path| {
            let name = path.to_string_lossy();
            name.starts_with("/memfd:smithay-") || name.starts_with("/memfd:xwayland-shared")
        })
        .collect()
}

#[test]
fn closed_sessions_release_wayland_keymaps_and_client_buffers() {
    for x11 in [false, true] {
        let (compositor, spec) = if x11 {
            (
                support::compositor_with_xwayland(320, 200),
                support::spec(env!("CARGO_BIN_EXE_test-client-x11"), &[]),
            )
        } else {
            (support::compositor(320, 200), support::test_client_spec())
        };
        let handle = compositor.handle();
        let app = support::launch(handle, spec).unwrap();
        support::wait_for_app(handle, app.id, |app| app.visible);
        support::screenshot(handle);
        compositor.shutdown().unwrap();

        // Smithay drops shared memory pools on a separate thread.
        let deadline = Instant::now() + support::TIMEOUT;
        loop {
            let held = shared_buffers();
            if held.is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "leaked buffers: {held:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

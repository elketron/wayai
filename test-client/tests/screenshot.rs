//! End-to-end: a real compositor, the real `test-client`, and screenshots of the result.

mod support;

use support::ClientProcess;
use test_client::pattern;
use wayai_core::{Command, InputAction, Resolution, ScreenPoint, request_blocking};

#[test]
fn empty_output_is_black_at_configured_size() {
    let compositor = support::compositor(64, 48);

    let shot = support::screenshot(compositor.handle());

    assert_eq!(shot.resolution(), Resolution::new(64, 48).unwrap());
    assert!(shot.rgba().chunks_exact(4).all(|px| px == [0, 0, 0, 255]));
    compositor.join().unwrap();
}

#[test]
fn window_fills_output_pixel_for_pixel() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());

    let shot = support::wait_for_screenshot(compositor.handle(), |shot| {
        shot.pixel(0, 0) == Some(pattern::TOP_LEFT)
    });

    // The quadrant split must land exactly on the output's center.
    assert_eq!(shot.pixel(159, 99), Some(pattern::TOP_LEFT));
    assert_eq!(shot.pixel(160, 99), Some(pattern::TOP_RIGHT));
    assert_eq!(shot.pixel(159, 100), Some(pattern::BOTTOM_LEFT));
    assert_eq!(shot.pixel(160, 100), Some(pattern::BOTTOM_RIGHT));
    assert_eq!(shot.pixel(319, 199), Some(pattern::BOTTOM_RIGHT));
    drop(client);
    compositor.join().unwrap();
}

#[test]
fn unchanged_frames_reuse_pixels_and_cursor_views_leave_the_checkpoint_clean() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let app = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, app.id, |a| a.visible);
    let snapshot = || {
        request_blocking(handle, |reply| Command::Snapshot {
            cursor: true,
            reply,
        })
        .unwrap()
    };
    let first = snapshot();
    assert_eq!(first.app, Some(app.id));
    assert!(std::ptr::eq(first.image.rgba(), first.clean.rgba()));
    let to = ScreenPoint::new(40, 40);
    support::input(handle, InputAction::Move { to }).unwrap();
    let moved = snapshot();
    assert!(moved.sequence > first.sequence);
    assert!(std::ptr::eq(first.clean.rgba(), moved.clean.rgba()));
    assert_eq!(moved.image.pixel(40, 40), Some([0, 0, 0, 255]));
    assert_eq!(moved.clean.pixel(40, 40), Some(pattern::TOP_LEFT));
    let unchanged = snapshot();
    assert_eq!(unchanged.sequence, moved.sequence);
    assert!(std::ptr::eq(unchanged.image.rgba(), moved.image.rgba()));
}

#[test]
fn agent_cursor_appears_where_the_pointer_is() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();

    let to = ScreenPoint::new(40, 40);
    support::input(compositor.handle(), InputAction::Move { to }).unwrap();
    let shot = support::screenshot(compositor.handle());

    // Tip outline at the pointer, white fill just below and right of it.
    assert_eq!(shot.pixel(40, 40), Some([0, 0, 0, 255]));
    assert_eq!(shot.pixel(43, 50), Some([255, 255, 255, 255]));
    // Away from the cursor the app is untouched.
    assert_eq!(shot.pixel(100, 40), Some(pattern::TOP_LEFT));
    drop(client);
    compositor.join().unwrap();
}

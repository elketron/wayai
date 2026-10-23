//! End-to-end: apps launched with their own resolution, and the output following the
//! visible app.

mod support;

use test_client::event::ClientEvent;
use test_client::pattern;
use wayai_core::{CommandError, InputAction, LaunchSpec, MouseButton, Resolution, ScreenPoint};

fn portrait() -> Resolution {
    Resolution::new(120, 240).expect("portrait size is in range")
}

fn with_resolution(mut spec: LaunchSpec, resolution: Resolution) -> LaunchSpec {
    spec.resolution = Some(resolution);
    spec
}

#[test]
fn portrait_app_gets_a_portrait_screen_with_exact_input() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let spec = with_resolution(support::test_client_spec(), portrait());

    let app = support::launch(handle, spec).unwrap();
    let shot = support::wait_for_screenshot(handle, |s| {
        s.resolution() == portrait() && s.pixel(119, 239) == Some(pattern::BOTTOM_RIGHT)
    });

    assert_eq!(app.resolution, portrait());
    assert_eq!(shot.pixel(59, 119), Some(pattern::TOP_LEFT));
    assert_eq!(shot.pixel(60, 120), Some(pattern::BOTTOM_RIGHT));

    let at = ScreenPoint::new(100, 200);
    let button = MouseButton::Left;
    support::input(handle, InputAction::Click { at, button }).unwrap();
    let events = support::app_events_until(handle, app.id, |e| {
        matches!(e, ClientEvent::Button { pressed: true, .. })
    });
    assert!(matches!(
        events.last(),
        Some(ClientEvent::Button {
            x: 100.0,
            y: 200.0,
            ..
        })
    ));

    // Inside the session's 320x200, but outside the visible app's 120x240.
    let at = ScreenPoint::new(130, 10);
    let outside = support::input(handle, InputAction::Click { at, button });
    assert!(matches!(
        outside,
        Err(CommandError::PointOutsideOutput { width: 120, .. })
    ));
}

#[test]
fn output_follows_the_visible_app() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let session = Resolution::new(320, 200).unwrap();
    let phone = support::launch(
        handle,
        with_resolution(support::test_client_spec(), portrait()),
    )
    .unwrap();
    support::wait_for_app(handle, phone.id, |app| app.visible);

    let desktop = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, desktop.id, |app| app.visible);
    support::wait_for_screenshot(handle, |shot| shot.resolution() == session);

    support::kill(handle, desktop.id).unwrap();
    support::wait_for_app(handle, phone.id, |app| app.visible);
    support::wait_for_screenshot(handle, |shot| {
        shot.resolution() == portrait() && shot.pixel(60, 120) == Some(pattern::BOTTOM_RIGHT)
    });
}

#[test]
fn x11_apps_get_their_resolution_too() {
    let compositor = support::compositor_with_xwayland(320, 200);
    let handle = compositor.handle();
    let spec = support::spec(env!("CARGO_BIN_EXE_test-client-x11"), &[]);

    support::launch(handle, with_resolution(spec, portrait())).unwrap();

    let shot = support::wait_for_screenshot(handle, |shot| {
        shot.resolution() == portrait() && shot.pixel(119, 239) == Some(pattern::BOTTOM_RIGHT)
    });
    assert_eq!(shot.pixel(59, 119), Some(pattern::TOP_LEFT));
}

#[test]
fn output_switches_at_launch_and_back_when_no_window_appears() {
    // Apps such as the Android emulator size themselves to the screen at startup, so the
    // screen must already have their resolution before their window exists.
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let spec = with_resolution(support::shell("sleep 0.3"), portrait());

    let app = support::launch(handle, spec).unwrap();
    let during = support::screenshot(handle).resolution();
    support::wait_for_exit(handle, app.id);

    assert_eq!(during, portrait());
    let session = Resolution::new(320, 200).unwrap();
    support::wait_for_screenshot(handle, |shot| shot.resolution() == session);
}

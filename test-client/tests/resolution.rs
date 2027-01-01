//! End-to-end: apps launched with their own resolution, and the output following the
//! visible app.

mod support;

use test_client::event::ClientEvent;
use test_client::pattern;
use wayai_compositor::CompositorHandle;
use wayai_core::{
    AppId, AppInfo, Command, CommandError, InputAction, LaunchSpec, MouseButton, Resolution,
    RuntimeResolution, ScreenPoint, request_blocking,
};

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
fn restarting_a_background_app_preserves_the_visible_output() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let desktop = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, desktop.id, |a| a.visible);
    let mut spec = with_resolution(support::test_client_spec(), portrait());
    spec.background = true;
    let phone = support::launch(handle, spec).unwrap();
    support::wait_for_app(handle, phone.id, |a| a.size.is_some());
    support::restart(handle, phone.id).unwrap();
    support::app_events_until(handle, phone.id, |e| matches!(e, ClientEvent::Drew { .. }));
    assert_eq!(support::screenshot(handle).resolution(), desktop.resolution);
    let quiet = request_blocking(handle, |reply| Command::QuietFor {
        min_pixels: 1,
        reply,
    })
    .unwrap();
    assert!(!quiet.is_zero());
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

fn resize(
    handle: &CompositorHandle,
    app: Option<AppId>,
    width: u32,
    height: u32,
) -> Result<AppInfo, CommandError> {
    let resolution = RuntimeResolution::new(width, height).expect("test sizes are allowed");
    request_blocking(handle, |reply| Command::SetResolution {
        app,
        resolution,
        reply,
    })
}

/// Waits until the screen is `width` x `height` with the test pattern drawn to its corner.
fn wait_for_pattern(handle: &CompositorHandle, width: u32, height: u32) {
    let size = Resolution::new(width, height).expect("test sizes are in range");
    // Until the client has drawn at the new size, its old buffer shows at (0, 0).
    support::wait_for_screenshot(handle, |shot| {
        shot.resolution() == size
            && shot.pixel(width - 1, height - 1) == Some(pattern::BOTTOM_RIGHT)
            && shot.pixel(width / 2 - 1, height / 2 - 1) == Some(pattern::TOP_LEFT)
            && shot.pixel(width / 2, height / 2) == Some(pattern::BOTTOM_RIGHT)
    });
}

/// Clicks at (x, y) and checks the app received the press at exactly that pixel.
fn click_lands(handle: &CompositorHandle, app: AppId, x: u32, y: u32) {
    let at = ScreenPoint::new(x, y);
    let button = MouseButton::Left;
    support::input(handle, InputAction::Click { at, button }).expect("the point is on screen");
    let events = support::app_events_until(handle, app, |e| {
        matches!(e, ClientEvent::Button { pressed: true, x: px, y: py, .. }
            if (*px - f64::from(x)).abs() < 0.5 && (*py - f64::from(y)).abs() < 0.5)
    });
    assert!(!events.is_empty());
}

#[test]
fn viewer_fit_rechecks_screen_ownership_and_permission_at_dispatch() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let first = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, first.id, |a| a.visible);
    let control = std::sync::Arc::new(wayai_core::DriveControl::new(true));
    let fit = |app| {
        request_blocking(handle, |reply| Command::Fit {
            app,
            resolution: RuntimeResolution::new(640, 480).unwrap(),
            control: control.clone(),
            driving: false,
            reply,
        })
        .unwrap()
    };
    let second = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, second.id, |a| a.visible);
    assert!(fit(first.id).is_none());
    control.lock_size(true, false);
    assert!(fit(second.id).is_none());
    control.lock_size(false, false);
    let driver = request_blocking(handle, |reply| Command::BeginDrive(control.clone(), reply))
        .unwrap()
        .unwrap();
    assert!(fit(second.id).is_none());
    drop(driver);
    assert_eq!(fit(second.id).unwrap().id, second.id);
    assert!(fit(second.id).is_none(), "unchanged");
    assert_eq!(
        support::switch_to(handle, first.id).unwrap().resolution,
        first.resolution
    );
}

#[test]
fn resizing_cancels_input_in_the_old_coordinate_system() {
    use wayai_core::TouchGesture;
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let app = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, app.id, |a| a.visible);
    let swipe = TouchGesture::swipe(
        ScreenPoint::new(10, 10),
        ScreenPoint::new(300, 180),
        std::time::Duration::from_secs(1),
    )
    .unwrap();
    std::thread::scope(|scope| {
        let moving = scope.spawn(|| support::input(handle, InputAction::Touch(swipe)));
        support::app_events_until(handle, app.id, |e| {
            matches!(e, ClientEvent::TouchDown { .. })
        });
        resize(handle, Some(app.id), 640, 400).unwrap();
        assert_eq!(moving.join().unwrap(), Err(CommandError::ScreenChanged));
    });
    wait_for_pattern(handle, 640, 400);
    click_lands(handle, app.id, 600, 380);
}

#[test]
fn a_running_app_is_resized_and_input_follows() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let app = support::launch(handle, support::test_client_spec()).unwrap();
    support::app_events_until(handle, app.id, |e| matches!(e, ClientEvent::KeyboardEnter));

    let resized = resize(handle, None, 640, 400).unwrap();

    assert_eq!(resized.id, app.id, "the visible app is resized by default");
    assert_eq!(resized.resolution, Resolution::new(640, 400).unwrap());
    // The client draws on every configure, at the size it was given.
    support::app_events_until(handle, app.id, |e| {
        matches!(
            e,
            ClientEvent::Drew {
                width: 640,
                height: 400
            }
        )
    });
    wait_for_pattern(handle, 640, 400);
    click_lands(handle, app.id, 600, 380);
    let listed = support::wait_for_app(handle, app.id, |app| app.size == Some((640, 400)));
    assert_eq!(listed.resolution, Resolution::new(640, 400).unwrap());

    // Smaller again: a point the old size allowed is now outside.
    resize(handle, Some(app.id), 400, 300).unwrap();
    wait_for_pattern(handle, 400, 300);
    let at = ScreenPoint::new(500, 100);
    let outside = support::input(
        handle,
        InputAction::Click {
            at,
            button: MouseButton::Left,
        },
    );
    assert!(matches!(
        outside,
        Err(CommandError::PointOutsideOutput {
            width: 400,
            height: 300,
            ..
        })
    ));
}

#[test]
fn switching_between_apps_keeps_each_resolution_after_a_resize() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let desktop = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, desktop.id, |app| app.visible);
    let phone = support::launch(
        handle,
        with_resolution(support::test_client_spec(), portrait()),
    )
    .unwrap();
    support::wait_for_app(handle, phone.id, |app| app.visible);

    // Resizing the app behind does not touch the screen.
    resize(handle, Some(desktop.id), 640, 400).unwrap();
    wait_for_pattern(handle, 120, 240);

    support::switch_to(handle, desktop.id).unwrap();
    wait_for_pattern(handle, 640, 400);
    click_lands(handle, desktop.id, 630, 390);

    support::switch_to(handle, phone.id).unwrap();
    wait_for_pattern(handle, 120, 240);
    click_lands(handle, phone.id, 100, 200);
}

#[test]
fn resizing_needs_a_running_app() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();

    assert_eq!(
        resize(handle, None, 640, 400),
        Err(CommandError::NoVisibleApp)
    );
    let app = support::launch(handle, support::shell("exit 0")).unwrap();
    support::wait_for_exit(handle, app.id);
    assert_eq!(
        resize(handle, Some(app.id), 640, 400),
        Err(CommandError::AppNotRunning(app.id))
    );
    assert_eq!(
        support::screenshot(handle).resolution(),
        Resolution::new(320, 200).unwrap()
    );
}

#[test]
fn an_x11_app_is_resized_too() {
    let compositor = support::compositor_with_xwayland(320, 200);
    let handle = compositor.handle();
    let spec = support::spec(env!("CARGO_BIN_EXE_test-client-x11"), &[]);
    let app = support::launch(handle, spec).unwrap();
    support::app_events_until(handle, app.id, |e| matches!(e, ClientEvent::KeyboardEnter));
    wait_for_pattern(handle, 320, 200);

    resize(handle, None, 640, 400).unwrap();

    support::app_events_until(handle, app.id, |e| {
        matches!(
            e,
            ClientEvent::Drew {
                width: 640,
                height: 400
            }
        )
    });
    wait_for_pattern(handle, 640, 400);
    click_lands(handle, app.id, 600, 380);
}

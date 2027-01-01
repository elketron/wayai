//! End-to-end: X11 apps through Xwayland, using `test-client-x11` launched by wayai.

mod support;

use test_client::event::ClientEvent;
use test_client::pattern;
use wayai_compositor::RunningCompositor;
use wayai_core::{AppId, InputAction, MouseButton, ScreenPoint};

const BTN_LEFT: u32 = 0x110;

/// A compositor with Xwayland and `test-client-x11` drawn and focused.
fn ready_x11_client() -> (RunningCompositor, AppId) {
    let compositor = support::compositor_with_xwayland(320, 200);
    let spec = support::spec(env!("CARGO_BIN_EXE_test-client-x11"), &[]);
    let app = support::launch(compositor.handle(), spec).expect("test-client-x11 launches");
    support::app_events_until(compositor.handle(), app.id, |e| {
        matches!(e, ClientEvent::Drew { width: 320, .. })
    });
    support::app_events_until(compositor.handle(), app.id, |e| {
        matches!(e, ClientEvent::KeyboardEnter)
    });
    (compositor, app.id)
}

fn typed(events: &[ClientEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            ClientEvent::Key {
                utf8: Some(text),
                pressed: true,
                ..
            } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn shutting_down_xwayland_releases_the_compositor_and_app_sockets() {
    let (compositor, id) = ready_x11_client();
    let runtime = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    let socket = runtime.join(compositor.socket_name());
    let app = runtime.join(format!(
        "{}-app{id}",
        compositor.socket_name().to_string_lossy()
    ));
    assert!(socket.exists() && app.exists());
    compositor.shutdown().unwrap();
    assert!(!socket.exists(), "leaked compositor socket: {socket:?}");
    assert!(!app.exists(), "leaked app socket: {app:?}");
}

#[test]
fn x11_window_fills_the_output_and_belongs_to_its_app() {
    let (compositor, id) = ready_x11_client();
    let handle = compositor.handle();

    let shot = support::wait_for_screenshot(handle, |shot| {
        shot.pixel(319, 199) == Some(pattern::BOTTOM_RIGHT)
    });

    assert_eq!(shot.pixel(159, 99), Some(pattern::TOP_LEFT));
    assert_eq!(shot.pixel(160, 99), Some(pattern::TOP_RIGHT));
    assert_eq!(shot.pixel(159, 100), Some(pattern::BOTTOM_LEFT));
    assert_eq!(shot.pixel(160, 100), Some(pattern::BOTTOM_RIGHT));
    let app = support::wait_for_app(handle, id, |app| app.visible);
    assert_eq!(app.title.as_deref(), Some("wayai test-client-x11"));
    assert_eq!(app.size, Some((320, 200)));
}

#[test]
fn click_lands_on_the_exact_pixel_in_an_x11_window() {
    let (compositor, id) = ready_x11_client();
    let handle = compositor.handle();

    let at = ScreenPoint::new(100, 50);
    let button = MouseButton::Left;
    support::input(handle, InputAction::Click { at, button }).unwrap();

    let events = support::app_events_until(handle, id, |e| {
        matches!(e, ClientEvent::Button { pressed: true, .. })
    });
    let expected = ClientEvent::Button {
        code: BTN_LEFT,
        pressed: true,
        x: 100.0,
        y: 50.0,
    };
    assert_eq!(events.last(), Some(&expected));
}

#[test]
fn keys_and_text_reach_an_x11_window() {
    let (compositor, id) = ready_x11_client();
    let handle = compositor.handle();

    let combo = "ctrl+s".parse().unwrap();
    support::input(handle, InputAction::Key { combo }).unwrap();
    let events = support::app_events_until(handle, id, |e| {
        matches!(
            e,
            ClientEvent::Key {
                keysym: 0x73,
                pressed: true,
                ..
            }
        )
    });
    let ctrl_held = events
        .iter()
        .any(|e| matches!(e, ClientEvent::Modifiers { ctrl: true, .. }));
    assert!(
        ctrl_held,
        "ctrl was not held when s was pressed: {events:#?}"
    );

    // More distinct non-US characters than one generated keymap holds, so it takes chunks.
    let text = "Hi! café Ω ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑ".to_owned();
    support::input(handle, InputAction::TypeText { text: text.clone() }).unwrap();
    let events = support::app_events_until(handle, id, |e| is_typed(e, "Ñ"));
    assert!(
        typed(&events).ends_with(&text),
        "typed {:?}",
        typed(&events)
    );

    // Back on the US layout for plain text. The app's log holds every event so far, so the
    // text ends in a character not typed before.
    let text = "OK?".to_owned();
    support::input(handle, InputAction::TypeText { text }).unwrap();
    let events = support::app_events_until(handle, id, |e| is_typed(e, "?"));
    assert!(
        typed(&events).ends_with("OK?"),
        "typed {:?}",
        typed(&events)
    );
}

fn is_typed(event: &ClientEvent, text: &str) -> bool {
    matches!(event, ClientEvent::Key { utf8: Some(t), pressed: true, .. } if t == text)
}

#[test]
fn x11_and_wayland_apps_share_one_stack() {
    let (compositor, x11) = ready_x11_client();
    let handle = compositor.handle();
    let wayland = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, wayland.id, |app| app.visible);

    support::kill(handle, wayland.id).unwrap();

    support::wait_for_app(handle, x11, |app| app.visible);
}

#[test]
fn launched_apps_get_xwaylands_display() {
    let compositor = support::compositor_with_xwayland(64, 48);
    let handle = compositor.handle();

    let app = support::launch(handle, support::shell("echo \"$DISPLAY\"")).unwrap();

    let logs = support::wait_for_exit(handle, app.id);
    assert!(
        logs.stdout.starts_with(':'),
        "DISPLAY was {:?}",
        logs.stdout
    );
}

#[test]
fn x11_menu_only_draws_and_receives_clicks_with_its_owner() {
    let compositor = support::compositor_with_xwayland(320, 200);
    let handle = compositor.handle();
    let spec = support::spec(
        env!("CARGO_BIN_EXE_test-client-x11"),
        &["--x11-secondary", "menu"],
    );
    let x11 = support::launch(handle, spec).unwrap();
    support::wait_for_screenshot(handle, |s| s.pixel(10, 10) == Some([255; 4]));
    let native = support::launch(handle, support::test_client_spec()).unwrap();
    support::wait_for_app(handle, native.id, |app| app.visible);
    assert_eq!(
        support::screenshot(handle).pixel(10, 10),
        Some(pattern::TOP_LEFT)
    );
    support::input(
        handle,
        InputAction::Click {
            at: ScreenPoint::new(10, 10),
            button: MouseButton::Left,
        },
    )
    .unwrap();
    support::app_events_until(handle, native.id, |e| {
        matches!(
            e,
            ClientEvent::Button {
                pressed: true,
                x: 10.0,
                y: 10.0,
                ..
            }
        )
    });
    support::switch_to(handle, x11.id).unwrap();
    // Sample away from the cursor tip at (10, 10).
    assert_eq!(support::screenshot(handle).pixel(40, 40), Some([255; 4]));
}

#[test]
fn auxiliary_utility_window_does_not_cover_main_window() {
    let compositor = support::compositor_with_xwayland(320, 200);
    let handle = compositor.handle();
    let spec = support::spec(
        env!("CARGO_BIN_EXE_test-client-x11"),
        &["--x11-secondary", "utility"],
    );
    let app = support::launch(handle, spec).expect("test-client-x11 launches");

    // Wait until the auxiliary utility window has been mapped and drawn at its own size.
    support::app_events_until(handle, app.id, |e| {
        matches!(
            e,
            ClientEvent::Drew {
                width: 54,
                height: 120
            }
        )
    });

    // The main NORMAL window must still be the visible window, not covered by the white utility
    // window.
    let shot = support::wait_for_screenshot(handle, |shot| {
        shot.pixel(319, 199) == Some(pattern::BOTTOM_RIGHT)
    });
    assert_eq!(shot.pixel(0, 0), Some(pattern::TOP_LEFT));
    assert_eq!(shot.pixel(319, 0), Some(pattern::TOP_RIGHT));
    let info = support::wait_for_app(handle, app.id, |a| a.visible);
    assert_eq!(info.title.as_deref(), Some("wayai test-client-x11"));
}

#[test]
fn dialog_window_appears_on_top_of_main_window() {
    let compositor = support::compositor_with_xwayland(320, 200);
    let handle = compositor.handle();
    let spec = support::spec(
        env!("CARGO_BIN_EXE_test-client-x11"),
        &["--x11-secondary", "dialog"],
    );
    let app = support::launch(handle, spec).expect("test-client-x11 launches");

    // The main window also has a white bottom-right quadrant. Wait for the
    // dialog itself, then check it covers the entire output.
    support::wait_for_app(handle, app.id, |a| {
        a.visible && a.title.as_deref() == Some("secondary")
    });
    let shot = support::wait_for_screenshot(handle, |shot| {
        shot.pixel(0, 0) == Some([255; 4]) && shot.pixel(319, 199) == Some([255; 4])
    });
    assert!(shot.rgba().chunks_exact(4).all(|pixel| pixel == [255; 4]));
}

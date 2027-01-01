//! End-to-end: agent input injected by the compositor, as seen by the real `test-client`.

mod support;

use support::ClientProcess;
use test_client::event::ClientEvent;
use wayai_compositor::RunningCompositor;
use wayai_core::{CommandError, InputAction, MouseButton, ScreenPoint};

const BTN_LEFT: u32 = 0x110;

fn ready_client() -> (RunningCompositor, ClientProcess) {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();
    (compositor, client)
}

fn is_button(event: &ClientEvent, pressed: bool) -> bool {
    matches!(event, ClientEvent::Button { pressed: p, .. } if *p == pressed)
}

#[test]
fn overlapping_clicks_keep_both_targets() {
    let (compositor, client) = ready_client();
    let handle = compositor.handle();
    let click = |x, y| {
        support::input(
            handle,
            InputAction::Click {
                at: ScreenPoint::new(x, y),
                button: MouseButton::Left,
            },
        )
    };
    std::thread::scope(|scope| {
        let first = scope.spawn(|| click(100, 50));
        client.wait_for(|e| matches!(e, ClientEvent::PointerMotion { .. }));
        click(280, 150).unwrap();
        first.join().unwrap().unwrap();
    });
    for (x, y) in [(100.0, 50.0), (280.0, 150.0)] {
        assert_eq!(
            client.wait_for(|e| is_button(e, true)),
            ClientEvent::Button {
                code: BTN_LEFT,
                pressed: true,
                x,
                y
            }
        );
    }
}

#[tokio::test]
async fn drive_releases_an_active_drag_and_cancels_the_queued_click() {
    use std::sync::Arc;
    use wayai_core::{Command, DriveControl, PersonInput, request, request_blocking};
    let (compositor, client) = ready_client();
    let handle = compositor.handle();
    let from = ScreenPoint::new(10, 10);
    let to = ScreenPoint::new(280, 150);
    let button = MouseButton::Left;
    let inject = || {
        request_blocking(handle, |reply| {
            Command::PersonInput(PersonInput::Move { to }, reply)
        })
    };
    assert_eq!(inject(), Err(CommandError::DriveInactive));
    let drag = InputAction::Drag { from, to, button };
    let click = InputAction::Click { at: to, button };
    let mut active = std::pin::pin!(request(handle, |r| Command::Input(drag, r)));
    let mut queued = std::pin::pin!(request(handle, |r| Command::Input(click, r)));
    assert!(futures_util::poll!(&mut active).is_pending());
    assert!(futures_util::poll!(&mut queued).is_pending());
    client.wait_for(|e| is_button(e, true));
    let control = Arc::new(DriveControl::new(true));
    let driver = request(handle, |r| Command::BeginDrive(control, r))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(active.await, Err(CommandError::InputInterrupted));
    assert_eq!(queued.await, Err(CommandError::InputInterrupted));
    client.wait_for(|e| is_button(e, false));
    inject().unwrap();
    drop(driver);
    assert_eq!(inject(), Err(CommandError::DriveInactive));
}

#[test]
fn click_lands_on_the_exact_pixel() {
    let (compositor, client) = ready_client();

    let at = ScreenPoint::new(100, 50);
    let button = MouseButton::Left;
    support::input(compositor.handle(), InputAction::Click { at, button }).unwrap();

    let press = client.wait_for(|e| is_button(e, true));
    let expected = ClientEvent::Button {
        code: BTN_LEFT,
        pressed: true,
        x: 100.0,
        y: 50.0,
    };
    assert_eq!(press, expected);
    client.wait_for(|e| is_button(e, false));
}

#[test]
fn drag_presses_moves_and_releases() {
    let (compositor, client) = ready_client();

    let action = InputAction::Drag {
        from: ScreenPoint::new(10, 10),
        to: ScreenPoint::new(200, 150),
        button: MouseButton::Left,
    };
    support::input(compositor.handle(), action).unwrap();

    let events = client.events_until(|e| is_button(e, false));
    let press = events.iter().position(|e| is_button(e, true)).unwrap();
    let moves = events[press..]
        .iter()
        .filter(|e| matches!(e, ClientEvent::PointerMotion { .. }))
        .count();
    assert!(matches!(
        events[press],
        ClientEvent::Button {
            x: 10.0,
            y: 10.0,
            ..
        }
    ));
    assert!(
        moves > 1,
        "a drag should move in steps, saw {moves} motions"
    );
    assert!(matches!(
        events.last(),
        Some(ClientEvent::Button {
            x: 200.0,
            y: 150.0,
            ..
        })
    ));
}

#[test]
fn scroll_sends_wheel_steps() {
    let (compositor, client) = ready_client();

    let at = ScreenPoint::new(10, 10);
    support::input(
        compositor.handle(),
        InputAction::Scroll { at, dx: 0, dy: 2 },
    )
    .unwrap();

    let axis = client.wait_for(|e| matches!(e, ClientEvent::Axis { .. }));
    assert!(matches!(
        axis,
        ClientEvent::Axis {
            dy_v120: 240,
            dx_v120: 0,
            ..
        }
    ));
}

#[test]
fn typed_text_arrives_as_key_presses() {
    let (compositor, client) = ready_client();

    let text = "Hi! 2".to_owned();
    support::input(compositor.handle(), InputAction::TypeText { text }).unwrap();

    let events = client.events_until(
        |e| matches!(e, ClientEvent::Key { utf8: Some(t), pressed: true, .. } if t == "2"),
    );
    let typed: String = events
        .iter()
        .filter_map(|e| match e {
            ClientEvent::Key {
                utf8: Some(text),
                pressed: true,
                ..
            } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(typed, "Hi! 2");
}

#[test]
fn key_combo_holds_its_modifiers() {
    let (compositor, client) = ready_client();

    let combo = "ctrl+s".parse().unwrap();
    support::input(compositor.handle(), InputAction::Key { combo }).unwrap();

    let events = client.events_until(|e| {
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
}

#[test]
fn rejects_points_outside_the_output() {
    let (compositor, _client) = ready_client();

    let at = ScreenPoint::new(320, 0);
    let button = MouseButton::Left;
    let result = support::input(compositor.handle(), InputAction::Click { at, button });

    assert!(matches!(
        result,
        Err(CommandError::PointOutsideOutput { x: 320, .. })
    ));
}

#[test]
fn rejects_unknown_keys_and_untypable_text() {
    let (compositor, _client) = ready_client();

    let combo = "ctrl+notakey".parse().unwrap();
    let unknown = support::input(compositor.handle(), InputAction::Key { combo });
    let text = "a\u{7}b".to_owned();
    let untypable = support::input(compositor.handle(), InputAction::TypeText { text });

    assert_eq!(unknown, Err(CommandError::UnknownKey("notakey".to_owned())));
    assert_eq!(
        untypable,
        Err(CommandError::UntypableText("\u{7}".to_owned()))
    );
}

/// Concatenates the text of key presses up to and including one producing `last`.
fn typed_until(client: &ClientProcess, last: &str) -> String {
    let events = client.events_until(
        |e| matches!(e, ClientEvent::Key { utf8: Some(t), pressed: true, .. } if t == last),
    );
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
fn types_text_beyond_the_us_layout_then_restores_it() {
    let (compositor, client) = ready_client();

    // More distinct non-US characters than one generated keymap holds, so it takes chunks.
    let text = "café ✓ 😀 Ünïcødé ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖ ΑΒΓΔΕ Ω".to_owned();
    support::input(
        compositor.handle(),
        InputAction::TypeText { text: text.clone() },
    )
    .unwrap();
    assert_eq!(typed_until(&client, "Ω"), text);

    // Back on the US layout: shifted characters and combos work as before.
    let text = "OK!".to_owned();
    support::input(compositor.handle(), InputAction::TypeText { text }).unwrap();
    assert_eq!(typed_until(&client, "!"), "OK!");
}

#[test]
fn generated_characters_never_reuse_a_real_keys_code() {
    // Regression: Qt also acts on raw keycodes, and 'e' once landed on Backspace's code,
    // so typing "naïve" in KWrite produced "naï".
    const KEY_BACKSPACE: u32 = 14;
    let (compositor, client) = ready_client();

    let text = "naïve!".to_owned();
    support::input(compositor.handle(), InputAction::TypeText { text }).unwrap();

    let events = client.events_until(
        |e| matches!(e, ClientEvent::Key { utf8: Some(t), pressed: true, .. } if t == "!"),
    );
    let backspace = events.iter().any(|e| {
        matches!(
            e,
            ClientEvent::Key {
                raw_code: KEY_BACKSPACE,
                ..
            }
        )
    });
    assert!(
        !backspace,
        "a typed character used Backspace's keycode: {events:#?}"
    );
}

#[test]
fn pointer_travels_to_its_target_instead_of_jumping() {
    // Regression: Swing menus in Android Studio ignored clicks from a pointer that jumped
    // straight onto an item; they act on hover only after seeing the pointer move.
    let (compositor, client) = ready_client();

    let at = ScreenPoint::new(200, 120);
    let button = MouseButton::Left;
    support::input(compositor.handle(), InputAction::Click { at, button }).unwrap();

    let events = client.events_until(|e| is_button(e, true));
    let moves: Vec<(f64, f64)> = events
        .iter()
        .filter_map(|e| match *e {
            ClientEvent::PointerEnter { x, y } | ClientEvent::PointerMotion { x, y } => {
                Some((x, y))
            }
            _ => None,
        })
        .collect();
    assert!(moves.len() >= 4, "expected a glide, saw {moves:?}");
    assert_eq!(moves.last(), Some(&(200.0, 120.0)));
}

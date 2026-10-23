//! End-to-end: popup menus that grab input, as toolkit menus do.

mod support;

use support::ClientProcess;
use test_client::event::ClientEvent;
use test_client::pattern;
use wayai_core::{InputAction, MouseButton, ScreenPoint};

const BTN_LEFT: u32 = 0x110;

/// Opens the test client's popup at (50, 40) and waits until it has the keyboard.
fn open_popup(compositor: &wayai_compositor::RunningCompositor, client: &ClientProcess) {
    let at = ScreenPoint::new(50, 40);
    let button = MouseButton::Right;
    support::input(compositor.handle(), InputAction::Click { at, button })
        .expect("the right click is on the output");
    client.wait_for(|e| matches!(e, ClientEvent::PopupDrew { .. }));
    client.wait_for(|e| matches!(e, ClientEvent::PopupFocused));
}

fn popup_visible(compositor: &wayai_compositor::RunningCompositor) -> bool {
    support::screenshot(compositor.handle()).pixel(55, 45) == Some(pattern::POPUP)
}

#[test]
fn escape_reaches_a_grabbing_popup_and_focus_returns_to_the_window() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();
    open_popup(&compositor, &client);

    let combo = "Escape".parse().unwrap();
    support::input(compositor.handle(), InputAction::Key { combo }).unwrap();

    client.wait_for(|e| {
        matches!(
            e,
            ClientEvent::PopupClosed {
                by_compositor: false
            }
        )
    });
    client.wait_for(|e| matches!(e, ClientEvent::KeyboardEnter));
    support::wait_for_screenshot(compositor.handle(), |shot| {
        shot.pixel(55, 45) == Some(pattern::TOP_LEFT)
    });
}

#[test]
fn clicking_outside_dismisses_the_popup_without_clicking_the_app() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();
    open_popup(&compositor, &client);

    let outside = ScreenPoint::new(250, 150);
    let button = MouseButton::Left;
    support::input(
        compositor.handle(),
        InputAction::Click {
            at: outside,
            button,
        },
    )
    .unwrap();
    // A later click shows whether the first one reached the app.
    let later = ScreenPoint::new(20, 20);
    support::input(
        compositor.handle(),
        InputAction::Click { at: later, button },
    )
    .unwrap();

    let events = client
        .events_until(|e| matches!(e, ClientEvent::Button { pressed: false, x, .. } if *x < 100.0));
    assert!(events.contains(&ClientEvent::PopupClosed {
        by_compositor: true
    }));
    let outside_presses = events
        .iter()
        .filter(|e| matches!(e, ClientEvent::Button { code: BTN_LEFT, x, .. } if *x > 200.0));
    assert_eq!(outside_presses.count(), 0, "{events:#?}");
    assert!(!popup_visible(&compositor));
}

#[test]
fn clicks_inside_the_popup_reach_it() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();
    open_popup(&compositor, &client);

    let inside = ScreenPoint::new(60, 50);
    let button = MouseButton::Left;
    support::input(
        compositor.handle(),
        InputAction::Click { at: inside, button },
    )
    .unwrap();

    client.wait_for(|e| {
        matches!(
            e,
            ClientEvent::Button {
                code: BTN_LEFT,
                pressed: false,
                ..
            }
        )
    });
    assert!(popup_visible(&compositor));
}

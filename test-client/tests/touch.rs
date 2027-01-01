//! End-to-end: touch gestures reach `test-client` as `wl_touch` events.

mod support;

use std::time::Duration;

use support::ClientProcess;
use test_client::event::ClientEvent;
use wayai_core::{CommandError, InputAction, ScreenPoint, TouchGesture};

fn touch_events(events: &[ClientEvent]) -> Vec<&ClientEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                ClientEvent::TouchDown { .. }
                    | ClientEvent::TouchMotion { .. }
                    | ClientEvent::TouchUp { .. }
            )
        })
        .collect()
}

#[test]
fn a_tap_touches_down_and_lifts_at_the_point() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();

    let tap = TouchGesture::tap(ScreenPoint::new(40, 30));
    support::input(compositor.handle(), InputAction::Touch(tap)).unwrap();

    let events = client.events_until(|e| matches!(e, ClientEvent::TouchUp { .. }));
    let touches = touch_events(&events);
    let ClientEvent::TouchDown { id, x, y } = touches[0] else {
        panic!("a tap starts with a touch down: {touches:?}");
    };
    assert_eq!((*x, *y), (40.0, 30.0));
    assert_eq!(touches.last(), Some(&&ClientEvent::TouchUp { id: *id }));
}

#[test]
fn drive_interrupts_swipes_and_exclusively_owns_the_seat() {
    use std::sync::Arc;
    use wayai_core::{Command, DriveControl, request_blocking};
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();
    let handle = compositor.handle();
    let control = Arc::new(DriveControl::new(true));
    let take =
        || request_blocking(handle, |reply| Command::BeginDrive(control.clone(), reply)).unwrap();
    let swipe = TouchGesture::swipe(
        ScreenPoint::new(30, 30),
        ScreenPoint::new(280, 60),
        Duration::from_secs(1),
    )
    .unwrap();
    let drive = std::thread::scope(|scope| {
        let gesture = scope.spawn(|| support::input(handle, InputAction::Touch(swipe)));
        client.wait_for(|e| matches!(e, ClientEvent::TouchDown { .. }));
        let drive = take().unwrap();
        assert_eq!(gesture.join().unwrap(), Err(CommandError::InputInterrupted));
        drive
    });
    assert!(take().is_none());
    let tap = InputAction::Touch(TouchGesture::tap(ScreenPoint::new(42, 42)));
    assert_eq!(
        support::input(handle, tap.clone()),
        Err(CommandError::PersonHasControls)
    );
    drop(drive);
    support::input(handle, tap).unwrap();
    client.wait_for(|e| matches!(e, ClientEvent::TouchUp { .. }));
}

#[test]
fn a_swipe_moves_one_finger_from_start_to_end() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();

    let swipe = TouchGesture::swipe(
        ScreenPoint::new(300, 100),
        ScreenPoint::new(20, 100),
        Duration::from_millis(200),
    )
    .unwrap();
    support::input(compositor.handle(), InputAction::Touch(swipe)).unwrap();

    let events = client.events_until(|e| matches!(e, ClientEvent::TouchUp { .. }));
    let xs: Vec<f64> = touch_events(&events)
        .iter()
        .filter_map(|e| match e {
            ClientEvent::TouchDown { x, .. } | ClientEvent::TouchMotion { x, .. } => Some(*x),
            _ => None,
        })
        .collect();
    assert_eq!(xs.first(), Some(&300.0));
    assert_eq!(xs.last(), Some(&20.0));
    assert!(xs.len() >= 10, "the finger moves in many frames: {xs:?}");
    assert!(xs.windows(2).all(|pair| pair[1] <= pair[0]), "{xs:?}");
}

#[test]
fn a_pinch_spreads_two_fingers() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();

    let pinch = TouchGesture::pinch(
        ScreenPoint::new(160, 100),
        40,
        200,
        Duration::from_millis(200),
    )
    .unwrap();
    support::input(compositor.handle(), InputAction::Touch(pinch)).unwrap();

    let mut events = client.events_until(|e| matches!(e, ClientEvent::TouchUp { .. }));
    events.extend(client.events_until(|e| matches!(e, ClientEvent::TouchUp { .. })));
    let mut last = std::collections::HashMap::new();
    for event in touch_events(&events) {
        if let ClientEvent::TouchDown { id, x, .. } | ClientEvent::TouchMotion { id, x, .. } = event
        {
            last.insert(*id, *x);
        }
    }
    assert_eq!(last.len(), 2, "two fingers: {events:?}");
    let mut xs: Vec<f64> = last.into_values().collect();
    xs.sort_by(f64::total_cmp);
    assert_eq!(xs, [60.0, 260.0]);
}

#[test]
fn touches_outside_the_output_are_rejected() {
    let compositor = support::compositor(64, 48);

    let tap = TouchGesture::tap(ScreenPoint::new(64, 10));
    let result = support::input(compositor.handle(), InputAction::Touch(tap));

    assert!(matches!(
        result,
        Err(CommandError::PointOutsideOutput { .. })
    ));
}

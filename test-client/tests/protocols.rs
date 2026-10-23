//! End-to-end: protocols real apps depend on. Each was found missing by running a real app
//! (Android Studio refuses to start without the clipboard and viewporter globals; menus in
//! every Wayland app stayed invisible without popup configures).

mod support;

use support::ClientProcess;
use test_client::event::ClientEvent;
use test_client::pattern;
use wayai_core::{InputAction, MouseButton, ScreenPoint};

#[test]
fn offers_the_globals_common_apps_require() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());

    let ClientEvent::Globals { interfaces } =
        client.wait_for(|e| matches!(e, ClientEvent::Globals { .. }))
    else {
        unreachable!("wait_for returns the matching event");
    };

    let required = [
        "wl_compositor",
        "wl_subcompositor",
        "wl_shm",
        "wl_seat",
        "wl_output",
        "xdg_wm_base",
        "zxdg_output_manager_v1",
        "wl_data_device_manager",
        "zwp_primary_selection_device_manager_v1",
        "wp_viewporter",
    ];
    let missing: Vec<&str> = required
        .into_iter()
        .filter(|name| !interfaces.iter().any(|offered| offered == name))
        .collect();
    assert!(
        missing.is_empty(),
        "missing globals {missing:?}; offered {interfaces:?}"
    );
}

#[test]
fn popups_appear_where_the_client_places_them() {
    let compositor = support::compositor(320, 200);
    let client = ClientProcess::launch(compositor.socket_name());
    client.wait_until_ready();

    let at = ScreenPoint::new(50, 40);
    let button = MouseButton::Right;
    support::input(compositor.handle(), InputAction::Click { at, button }).unwrap();
    client.wait_for(|e| matches!(e, ClientEvent::PopupDrew { .. }));

    let (width, height) = pattern::POPUP_SIZE;
    let shot = support::wait_for_screenshot(compositor.handle(), |shot| {
        shot.pixel(55, 45) == Some(pattern::POPUP)
    });
    assert_eq!(
        shot.pixel(50 + width - 1, 40 + height - 1),
        Some(pattern::POPUP)
    );
    assert_eq!(shot.pixel(50 + width + 2, 45), Some(pattern::TOP_LEFT));
    assert_eq!(shot.pixel(45, 40), Some(pattern::TOP_LEFT));
}

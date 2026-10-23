//! End-to-end: the clipboard is shared between apps, Wayland and X11 alike.

mod support;

use test_client::event::ClientEvent;
use wayai_compositor::RunningCompositor;
use wayai_core::LaunchSpec;

fn wayland(args: &[&str]) -> LaunchSpec {
    support::spec(env!("CARGO_BIN_EXE_test-client"), args)
}

fn x11(args: &[&str]) -> LaunchSpec {
    support::spec(env!("CARGO_BIN_EXE_test-client-x11"), args)
}

/// Launches `copier` and waits until it owns the clipboard, then launches `paster` on top
/// and returns what it pasted.
fn copy_then_paste(
    compositor: &RunningCompositor,
    copier: LaunchSpec,
    paster: LaunchSpec,
) -> String {
    let handle = compositor.handle();
    let copier = support::launch(handle, copier).expect("the copier launches");
    let copy_events = support::app_events_until(handle, copier.id, |e| {
        matches!(e, ClientEvent::Copied | ClientEvent::Error { .. })
    });
    assert_eq!(
        copy_events.last(),
        Some(&ClientEvent::Copied),
        "{copy_events:#?}"
    );

    let paster = support::launch(handle, paster).expect("the paster launches");
    let paste_events = support::app_events_until(handle, paster.id, |e| {
        matches!(e, ClientEvent::Pasted { .. } | ClientEvent::Error { .. })
    });
    match paste_events.last() {
        Some(ClientEvent::Pasted { text }) => text.clone(),
        other => panic!("nothing pasted: {other:?}"),
    }
}

#[test]
fn wayland_apps_share_the_clipboard() {
    let compositor = support::compositor(320, 200);

    let text = copy_then_paste(
        &compositor,
        wayland(&["--copy", "from wayland ✓"]),
        wayland(&["--paste"]),
    );

    assert_eq!(text, "from wayland ✓");
}

#[test]
fn x11_apps_paste_what_wayland_apps_copied() {
    let compositor = support::compositor_with_xwayland(320, 200);

    let text = copy_then_paste(
        &compositor,
        wayland(&["--copy", "wayland to x11 ✓"]),
        x11(&["--paste"]),
    );

    assert_eq!(text, "wayland to x11 ✓");
}

#[test]
fn wayland_apps_paste_what_x11_apps_copied() {
    let compositor = support::compositor_with_xwayland(320, 200);

    let text = copy_then_paste(
        &compositor,
        x11(&["--copy", "x11 to wayland ✓"]),
        wayland(&["--paste"]),
    );

    assert_eq!(text, "x11 to wayland ✓");
}

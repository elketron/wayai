//! End-to-end: compositing on the GPU, and clients handing over GPU buffers (dmabufs).
//! These need a GPU render node; without one they pass trivially.

mod support;

use test_client::event::ClientEvent;
use test_client::pattern;
use wayai_compositor::{CompositorHandle, RendererChoice};
use wayai_core::{AppId, Screenshot};

const DMABUF_GLOBAL: &str = "zwp_linux_dmabuf_v1";

fn dmabuf_client_spec() -> wayai_core::LaunchSpec {
    support::spec(env!("CARGO_BIN_EXE_test-client-dmabuf"), &[])
}

/// The quadrant pattern fills the 320x200 output exactly.
fn assert_pattern(shot: &Screenshot) {
    assert_eq!(shot.pixel(159, 99), Some(pattern::TOP_LEFT));
    assert_eq!(shot.pixel(160, 99), Some(pattern::TOP_RIGHT));
    assert_eq!(shot.pixel(159, 100), Some(pattern::BOTTOM_LEFT));
    assert_eq!(shot.pixel(160, 100), Some(pattern::BOTTOM_RIGHT));
    assert_eq!(shot.pixel(319, 199), Some(pattern::BOTTOM_RIGHT));
}

fn globals_of(handle: &CompositorHandle, id: AppId) -> Vec<String> {
    let events = support::app_events_until(handle, id, |event| {
        matches!(event, ClientEvent::Globals { .. })
    });
    match events.last() {
        Some(ClientEvent::Globals { interfaces }) => interfaces.clone(),
        other => panic!("expected globals, got {other:?}"),
    }
}

#[test]
fn gpu_renderer_draws_memory_buffers_and_offers_dmabufs() {
    if !support::has_render_node() {
        return;
    }
    let compositor = support::compositor_with_renderer(320, 200, RendererChoice::Gpu(None));
    let handle = compositor.handle();

    let app = support::launch(handle, support::test_client_spec()).unwrap();
    let shot =
        support::wait_for_screenshot(handle, |shot| shot.pixel(0, 0) == Some(pattern::TOP_LEFT));

    assert_pattern(&shot);
    assert!(
        globals_of(handle, app.id)
            .iter()
            .any(|name| name == DMABUF_GLOBAL)
    );
    drop(compositor);
}

#[test]
fn software_renderer_does_not_offer_dmabufs() {
    let compositor = support::compositor_with_renderer(64, 48, RendererChoice::Software);
    let handle = compositor.handle();

    let app = support::launch(handle, support::test_client_spec()).unwrap();

    assert!(
        !globals_of(handle, app.id)
            .iter()
            .any(|name| name == DMABUF_GLOBAL)
    );
    drop(compositor);
}

#[test]
fn dmabuf_from_a_client_reaches_the_screen() {
    if !support::has_render_node() {
        return;
    }
    let compositor = support::compositor_with_renderer(320, 200, RendererChoice::Gpu(None));
    let handle = compositor.handle();

    let app = support::launch(handle, dmabuf_client_spec()).unwrap();
    let events = support::app_events_until(handle, app.id, |event| {
        matches!(event, ClientEvent::Drew { .. } | ClientEvent::Error { .. })
    });
    assert_eq!(
        events.last(),
        Some(&ClientEvent::Drew {
            width: 320,
            height: 200
        })
    );
    let shot =
        support::wait_for_screenshot(handle, |shot| shot.pixel(0, 0) == Some(pattern::TOP_LEFT));

    assert_pattern(&shot);
    drop(compositor);
}

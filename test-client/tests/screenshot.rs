//! End-to-end: a real compositor, the real `test-client`, and screenshots of the result.

mod support;

use test_client::pattern;
use wayai_compositor::CompositorConfig;
use wayai_core::Resolution;

fn config(width: u32, height: u32) -> CompositorConfig {
    CompositorConfig {
        resolution: Resolution::new(width, height).expect("test resolutions are in range"),
        socket_name: None,
    }
}

#[test]
fn empty_output_is_black_at_configured_size() {
    let compositor = wayai_compositor::spawn(config(64, 48)).unwrap();

    let shot = support::screenshot(compositor.handle());

    assert_eq!(shot.resolution(), Resolution::new(64, 48).unwrap());
    assert!(shot.rgba().chunks_exact(4).all(|px| px == [0, 0, 0, 255]));
    compositor.join().unwrap();
}

#[test]
fn window_fills_output_pixel_for_pixel() {
    let compositor = wayai_compositor::spawn(config(320, 200)).unwrap();
    let client = support::launch_test_client(compositor.socket_name());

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

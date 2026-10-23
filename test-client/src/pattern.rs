//! The test pattern: the window split into four solid quadrants. The split lands exactly at
//! `(width / 2, height / 2)`, so tests can check that the window fills the output 1:1.

pub const TOP_LEFT: [u8; 4] = [255, 0, 0, 255];
pub const TOP_RIGHT: [u8; 4] = [0, 255, 0, 255];
pub const BOTTOM_LEFT: [u8; 4] = [0, 0, 255, 255];
pub const BOTTOM_RIGHT: [u8; 4] = [255, 255, 255, 255];
/// Fill of the popup `test-client` opens on a right click.
pub const POPUP: [u8; 4] = [255, 0, 255, 255];
/// Size of that popup; it opens down and to the right of the click.
pub const POPUP_SIZE: (u32, u32) = (40, 30);

/// RGBA color of the pattern at `(x, y)` in a `width` x `height` window.
#[must_use]
pub fn color_at(x: usize, y: usize, width: usize, height: usize) -> [u8; 4] {
    match (x < width / 2, y < height / 2) {
        (true, true) => TOP_LEFT,
        (false, true) => TOP_RIGHT,
        (true, false) => BOTTOM_LEFT,
        (false, false) => BOTTOM_RIGHT,
    }
}

/// Fills a `wl_shm` ARGB8888 buffer (little-endian, so bytes B, G, R, A) with the pattern.
pub fn fill_argb8888(canvas: &mut [u8], width: usize, height: usize) {
    for (index, pixel) in canvas.chunks_exact_mut(4).enumerate() {
        let [r, g, b, a] = color_at(index % width, index / width, width, height);
        pixel.copy_from_slice(&[b, g, r, a]);
    }
}

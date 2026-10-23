//! The agent cursor: a plain arrow, white with a black outline, tip at the top-left pixel so
//! the hotspot is the cursor's location.

/// `(WIDTH, HEIGHT)` in the type smithay buffers use.
pub const SIZE: (i32, i32) = (12, 17);

const WIDTH: usize = 12;
const HEIGHT: usize = 17;
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// The arrow as ARGB8888 bytes (little-endian, so B, G, R, A per pixel).
pub fn arrow_argb8888() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(WIDTH * HEIGHT * 4);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            bytes.extend_from_slice(&pixel(x, y));
        }
    }
    bytes
}

fn pixel(x: usize, y: usize) -> [u8; 4] {
    if !inside(x, y) {
        return CLEAR;
    }
    let edge = x == 0
        || !inside(x + 1, y)
        || !inside(x, y + 1)
        || y == 0
        || !inside(x - 1, y)
        || !inside(x, y - 1);
    if edge { BLACK } else { WHITE }
}

/// A right triangle: vertical left edge, slanted right edge, flat bottom.
fn inside(x: usize, y: usize) -> bool {
    y < HEIGHT - 1 && x * 10 <= y * 7 + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_is_outlined_and_body_is_filled() {
        assert_eq!(pixel(0, 0), BLACK);
        assert_eq!(pixel(3, 10), WHITE);
        assert_eq!(pixel(WIDTH - 1, 0), CLEAR);
    }

    #[test]
    fn size_matches_dimensions() {
        assert_eq!(
            SIZE,
            (WIDTH.try_into().unwrap(), HEIGHT.try_into().unwrap())
        );
    }

    #[test]
    fn buffer_matches_size() {
        assert_eq!(arrow_argb8888().len(), WIDTH * HEIGHT * 4);
    }
}

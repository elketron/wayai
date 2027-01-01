//! The agent cursor: a plain arrow, white with a black outline, tip at the top-left pixel so
//! the hotspot is the cursor's location.

use crate::{Resolution, ScreenPoint};

const WIDTH: usize = 12;
const HEIGHT: usize = 17;
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

pub fn draw(bytes: &mut [u8], size: Resolution, tip: ScreenPoint) {
    let stride = size.width() as usize;
    let left = tip.x() as usize;
    let top = tip.y() as usize;
    for y in 0..HEIGHT.min((size.height() as usize).saturating_sub(top)) {
        for x in 0..WIDTH.min(stride.saturating_sub(left)) {
            let color = pixel(x, y);
            if color == CLEAR {
                continue;
            }
            let offset = ((top + y) * stride + left + x) * 4;
            bytes[offset..offset + 4].copy_from_slice(&color);
        }
    }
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
    fn clips_at_bottom_right() {
        let mut rgba = [255; 16];
        draw(
            &mut rgba,
            Resolution::new(2, 2).unwrap(),
            ScreenPoint::new(1, 1),
        );
        assert_eq!(rgba[..12], [255; 12]);
        assert_eq!(rgba[12..], BLACK);
    }
}

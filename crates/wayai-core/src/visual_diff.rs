//! Visual assertions: comparing a screenshot with a golden one, and picturing the result.

use crate::{Region, Resolution, Scale, ScreenDiff, ScreenPoint, Screenshot, ScreenshotError};

/// Gap between the panels of a diff image, in pixels.
const GAP: u32 = 8;
const GAP_COLOR: [u8; 4] = [64, 64, 64, 255];
const DIFF_COLOR: [u8; 4] = [255, 0, 64, 255];
/// Diff images wider than this are scaled down to it.
const MAX_IMAGE_WIDTH: u32 = 3072;

/// Compares `current` with `golden` pixel by pixel. A pixel differs when any of R, G, B
/// differs by more than `tolerance`; pixels inside `ignore` (in the screenshots' own
/// coordinates) are skipped.
///
/// # Errors
/// [`ScreenshotError::SizeMismatch`] if the two are not the same size.
pub fn compare(
    golden: &Screenshot,
    current: &Screenshot,
    tolerance: u8,
    ignore: &[Region],
) -> Result<ScreenDiff, ScreenshotError> {
    let size = golden.resolution();
    if current.resolution() != size {
        return Err(ScreenshotError::SizeMismatch {
            expected: size,
            actual: current.resolution(),
        });
    }
    let width = size.width() as usize;
    let mut diff = ScreenDiff {
        differing: 0,
        compared: 0,
        bounds: None,
        mask: vec![false; golden.rgba().len() / 4],
    };
    let pixels = golden
        .rgba()
        .chunks_exact(4)
        .zip(current.rgba().chunks_exact(4));
    for (index, (expected, actual)) in pixels.enumerate() {
        let point = point_at(index, width);
        if ignore.iter().any(|region| contains(*region, point)) {
            continue;
        }
        diff.compared += 1;
        if !differs(expected, actual, tolerance) {
            continue;
        }
        diff.differing += 1;
        diff.mask[index] = true;
        diff.bounds = Some(grow(diff.bounds, point));
    }
    Ok(diff)
}

/// Golden, current and the differences side by side; differing pixels are drawn in red over
/// a faded copy of the current screen. Each panel is scaled down when the three would be
/// wider than `MAX_IMAGE_WIDTH`.
///
/// # Panics
/// Never for a `diff` computed from these two screenshots: its mask has one entry per pixel.
#[must_use]
pub fn diff_image(golden: &Screenshot, current: &Screenshot, diff: &ScreenDiff) -> Screenshot {
    let marked: Vec<u8> = current
        .rgba()
        .chunks_exact(4)
        .zip(&diff.mask)
        .flat_map(|(pixel, &differs)| if differs { DIFF_COLOR } else { fade(pixel) })
        .collect();
    let marked =
        Screenshot::new(current.resolution(), marked).expect("one marked pixel per current pixel");
    let width = golden.resolution().width();
    // Half a pixel of margin, since scaling rounds sizes to the nearest pixel.
    let panel_width = f64::from((MAX_IMAGE_WIDTH - GAP * 2) / 3) - 0.5;
    let scale = Scale::new((panel_width / f64::from(width)).min(1.0)).unwrap_or(Scale::FULL);
    let panels = [golden, current, &marked].map(|panel| panel.downscale(scale));
    side_by_side(&panels)
}

/// Same-size panels joined left to right with a gap between them.
fn side_by_side(panels: &[Screenshot; 3]) -> Screenshot {
    let size = panels[0].resolution();
    let row_bytes = size.width() as usize * 4;
    let width = size.width() * 3 + GAP * 2;
    let mut rgba = Vec::with_capacity(width as usize * size.height() as usize * 4);
    for row in 0..size.height() as usize {
        let rows = panels
            .iter()
            .map(|panel| &panel.rgba()[row * row_bytes..(row + 1) * row_bytes]);
        for (index, bytes) in rows.enumerate() {
            if index > 0 {
                rgba.extend(GAP_COLOR.repeat(GAP as usize));
            }
            rgba.extend_from_slice(bytes);
        }
    }
    let resolution = Resolution::new(width, size.height())
        .expect("panels are scaled to fit within MAX_IMAGE_WIDTH");
    Screenshot::new(resolution, rgba).expect("the panels add up to the image size")
}

fn point_at(index: usize, width: usize) -> ScreenPoint {
    let x = u32::try_from(index % width).expect("x is below the width, a u32");
    let y = u32::try_from(index / width).expect("y is below the height, a u32");
    ScreenPoint::new(x, y)
}

fn differs(expected: &[u8], actual: &[u8], tolerance: u8) -> bool {
    expected[..3]
        .iter()
        .zip(&actual[..3])
        .any(|(a, b)| a.abs_diff(*b) > tolerance)
}

fn contains(region: Region, point: ScreenPoint) -> bool {
    let (origin, size) = (region.origin(), region.size());
    (origin.x()..origin.x() + size.width()).contains(&point.x())
        && (origin.y()..origin.y() + size.height()).contains(&point.y())
}

/// `bounds` grown to include `point`.
fn grow(bounds: Option<Region>, point: ScreenPoint) -> Region {
    let Some(bounds) = bounds else {
        return Region::new(point, Resolution::new(1, 1).expect("1x1 is valid"));
    };
    let (origin, size) = (bounds.origin(), bounds.size());
    let left = origin.x().min(point.x());
    let top = origin.y().min(point.y());
    let right = (origin.x() + size.width()).max(point.x() + 1);
    let bottom = (origin.y() + size.height()).max(point.y() + 1);
    let size = Resolution::new(right - left, bottom - top)
        .expect("a box around pixels of a valid screenshot is a valid size");
    Region::new(ScreenPoint::new(left, top), size)
}

/// A pixel at half contrast towards grey, so marked differences stand out.
fn fade(pixel: &[u8]) -> [u8; 4] {
    let half = |channel: u8| channel / 2 + 64;
    [half(pixel[0]), half(pixel[1]), half(pixel[2]), 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, color: [u8; 4]) -> Screenshot {
        let size = Resolution::new(width, height).unwrap();
        Screenshot::new(size, color.repeat((width * height) as usize)).unwrap()
    }

    fn with_pixel(shot: &Screenshot, x: u32, y: u32, color: [u8; 4]) -> Screenshot {
        let mut rgba = shot.rgba().to_vec();
        let index = ((y * shot.resolution().width() + x) * 4) as usize;
        rgba[index..index + 4].copy_from_slice(&color);
        Screenshot::new(shot.resolution(), rgba).unwrap()
    }

    fn region(x: u32, y: u32, width: u32, height: u32) -> Region {
        Region::new(
            ScreenPoint::new(x, y),
            Resolution::new(width, height).unwrap(),
        )
    }

    #[test]
    fn identical_screens_match() {
        let golden = solid(10, 10, [10, 20, 30, 255]);

        let diff = compare(&golden, &golden, 0, &[]).unwrap();

        assert_eq!((diff.differing, diff.compared), (0, 100));
        assert_eq!(diff.bounds, None);
    }

    #[test]
    fn differences_beyond_the_tolerance_are_counted_and_bounded() {
        let golden = solid(10, 10, [100, 100, 100, 255]);
        let current = with_pixel(&golden, 2, 3, [255, 0, 0, 255]);
        let current = with_pixel(&current, 6, 8, [0, 0, 255, 255]);
        let slight = with_pixel(&golden, 5, 5, [104, 100, 100, 255]);

        let diff = compare(&golden, &current, 8, &[]).unwrap();

        assert_eq!(diff.differing, 2);
        assert_eq!(diff.bounds, Some(region(2, 3, 5, 6)));
        assert_eq!(compare(&golden, &slight, 8, &[]).unwrap().differing, 0);
        assert_eq!(compare(&golden, &slight, 3, &[]).unwrap().differing, 1);
    }

    #[test]
    fn ignored_regions_are_not_compared() {
        let golden = solid(10, 10, [0, 0, 0, 255]);
        let current = with_pixel(&golden, 1, 1, [255, 255, 255, 255]);

        let diff = compare(&golden, &current, 0, &[region(0, 0, 2, 2)]).unwrap();

        assert_eq!((diff.differing, diff.compared), (0, 96));
    }

    #[test]
    fn different_sizes_do_not_compare() {
        let result = compare(&solid(4, 4, [0; 4]), &solid(4, 5, [0; 4]), 0, &[]);

        assert!(matches!(result, Err(ScreenshotError::SizeMismatch { .. })));
    }

    #[test]
    fn diff_image_shows_three_panels_with_differences_in_red() {
        let golden = solid(4, 2, [0, 0, 0, 255]);
        let current = with_pixel(&golden, 1, 0, [255, 255, 255, 255]);
        let diff = compare(&golden, &current, 0, &[]).unwrap();

        let image = diff_image(&golden, &current, &diff);

        assert_eq!(image.resolution(), Resolution::new(4 * 3 + 16, 2).unwrap());
        assert_eq!(image.pixel(1, 0), Some([0, 0, 0, 255]), "golden panel");
        assert_eq!(
            image.pixel(4 + 8 + 1, 0),
            Some([255, 255, 255, 255]),
            "current panel"
        );
        assert_eq!(
            image.pixel(2 * (4 + 8) + 1, 0),
            Some(DIFF_COLOR),
            "diff panel"
        );
    }

    #[test]
    fn diff_images_of_wide_screens_are_scaled_to_fit() {
        let golden = solid(4000, 10, [0, 0, 0, 255]);
        let diff = compare(&golden, &golden, 0, &[]).unwrap();

        let image = diff_image(&golden, &golden, &diff);

        assert!(image.resolution().width() <= MAX_IMAGE_WIDTH);
    }
}

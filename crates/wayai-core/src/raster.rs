//! Drawing annotations into RGBA pixels, for screenshots that show a person's markup.
//! Comment text is not drawn (there is no font); comments show as a ring marker and their
//! text travels as data.

use crate::{Annotation, Region, Resolution, ScreenPoint};

const INK: [u8; 3] = [230, 40, 40];
const HIGHLIGHT: [u8; 3] = [255, 220, 0];
/// How much of the highlight color covers the pixels under it, out of 256.
const HIGHLIGHT_ALPHA: u16 = 90;
/// Pixels on each side of a stroke's center line.
const STROKE_RADIUS: i64 = 1;
const ARROW_HEAD: f64 = 14.0;
/// Half-angle of the arrow head, in radians (about 25 degrees).
const ARROW_SPREAD: f64 = 0.44;
const COMMENT_RADIUS: f64 = 9.0;

/// A tightly packed RGBA image to draw into.
pub struct Canvas<'a> {
    pub rgba: &'a mut [u8],
    pub resolution: Resolution,
}

pub fn draw(canvas: &mut Canvas<'_>, annotations: &[Annotation]) {
    for annotation in annotations {
        draw_one(canvas, annotation);
    }
}

fn draw_one(canvas: &mut Canvas<'_>, annotation: &Annotation) {
    match annotation {
        Annotation::Pen { points } => {
            for pair in points.windows(2) {
                line(canvas, point(pair[0]), point(pair[1]));
            }
            if let [only] = points.as_slice() {
                stamp(canvas, point(*only));
            }
        }
        Annotation::Arrow { from, to } => arrow(canvas, point(*from), point(*to)),
        Annotation::Box { region, .. } => outline(canvas, *region),
        Annotation::Highlight { region } => highlight(canvas, *region),
        Annotation::Comment { at, .. } => ring(canvas, point(*at)),
    }
}

fn point(p: ScreenPoint) -> (f64, f64) {
    (f64::from(p.x()), f64::from(p.y()))
}

fn arrow(canvas: &mut Canvas<'_>, from: (f64, f64), to: (f64, f64)) {
    line(canvas, from, to);
    let angle = (from.1 - to.1).atan2(from.0 - to.0);
    for side in [-ARROW_SPREAD, ARROW_SPREAD] {
        let end = (
            to.0 + ARROW_HEAD * (angle + side).cos(),
            to.1 + ARROW_HEAD * (angle + side).sin(),
        );
        line(canvas, to, end);
    }
}

fn outline(canvas: &mut Canvas<'_>, region: Region) {
    let (left, top) = point(region.origin());
    let right = left + f64::from(region.size().width()) - 1.0;
    let bottom = top + f64::from(region.size().height()) - 1.0;
    let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];
    for i in 0..corners.len() {
        line(canvas, corners[i], corners[(i + 1) % corners.len()]);
    }
}

fn highlight(canvas: &mut Canvas<'_>, region: Region) {
    let origin = region.origin();
    let (width, height) = (region.size().width(), region.size().height());
    for y in origin.y()..origin.y().saturating_add(height) {
        for x in origin.x()..origin.x().saturating_add(width) {
            blend(canvas, x, y);
        }
    }
}

fn ring(canvas: &mut Canvas<'_>, center: (f64, f64)) {
    const SEGMENTS: u32 = 32;
    let at = |i: u32| {
        let angle = f64::from(i) / f64::from(SEGMENTS) * std::f64::consts::TAU;
        (
            center.0 + COMMENT_RADIUS * angle.cos(),
            center.1 + COMMENT_RADIUS * angle.sin(),
        )
    };
    for i in 0..SEGMENTS {
        line(canvas, at(i), at(i + 1));
    }
    stamp(canvas, center);
}

/// A thick line: the brush stamped at every pixel step along it.
fn line(canvas: &mut Canvas<'_>, from: (f64, f64), to: (f64, f64)) {
    let steps = (to.0 - from.0)
        .abs()
        .max((to.1 - from.1).abs())
        .ceil()
        .max(1.0);
    let mut step = 0.0;
    while step <= steps {
        let t = step / steps;
        stamp(
            canvas,
            (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t),
        );
        step += 1.0;
    }
}

/// A square brush of side `2 * STROKE_RADIUS + 1` centered on `at`.
fn stamp(canvas: &mut Canvas<'_>, at: (f64, f64)) {
    let (cx, cy) = (round(at.0), round(at.1));
    for dy in -STROKE_RADIUS..=STROKE_RADIUS {
        for dx in -STROKE_RADIUS..=STROKE_RADIUS {
            paint(canvas, cx + dx, cy + dy, INK);
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "screen coordinates are far inside i64; out-of-range values are clipped later"
)]
fn round(value: f64) -> i64 {
    value.round() as i64
}

fn paint(canvas: &mut Canvas<'_>, x: i64, y: i64, color: [u8; 3]) {
    let Some(index) = index(canvas.resolution, x, y) else {
        return;
    };
    canvas.rgba[index..index + 3].copy_from_slice(&color);
    canvas.rgba[index + 3] = 255;
}

fn blend(canvas: &mut Canvas<'_>, x: u32, y: u32) {
    let Some(index) = index(canvas.resolution, x.into(), y.into()) else {
        return;
    };
    for (channel, &color) in canvas.rgba[index..index + 3].iter_mut().zip(&HIGHLIGHT) {
        let mixed = (u16::from(*channel) * (256 - HIGHLIGHT_ALPHA)
            + u16::from(color) * HIGHLIGHT_ALPHA)
            / 256;
        *channel = u8::try_from(mixed).unwrap_or(u8::MAX);
    }
}

/// Byte offset of pixel `(x, y)`, or `None` outside the image.
fn index(resolution: Resolution, x: i64, y: i64) -> Option<usize> {
    let x = u32::try_from(x).ok().filter(|&x| x < resolution.width())?;
    let y = u32::try_from(y).ok().filter(|&y| y < resolution.height())?;
    Some((y as usize * resolution.width() as usize + x as usize) * 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white(width: u32, height: u32) -> (Vec<u8>, Resolution) {
        let resolution = Resolution::new(width, height).unwrap();
        (vec![255; (width * height * 4) as usize], resolution)
    }

    fn pixel(rgba: &[u8], resolution: Resolution, x: i64, y: i64) -> [u8; 4] {
        let i = index(resolution, x, y).unwrap();
        rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn box_outlines_without_filling() {
        let (mut rgba, resolution) = white(20, 20);
        let region = Region::new(ScreenPoint::new(5, 5), Resolution::new(10, 10).unwrap());
        draw(
            &mut Canvas {
                rgba: &mut rgba,
                resolution,
            },
            &[Annotation::Box { region, text: None }],
        );

        assert_eq!(pixel(&rgba, resolution, 5, 10)[..3], INK);
        assert_eq!(pixel(&rgba, resolution, 14, 14)[..3], INK);
        assert_eq!(pixel(&rgba, resolution, 10, 10), [255; 4]);
    }

    #[test]
    fn highlight_tints_and_leaves_the_rest() {
        let (mut rgba, resolution) = white(10, 10);
        let region = Region::new(ScreenPoint::new(0, 0), Resolution::new(5, 5).unwrap());
        draw(
            &mut Canvas {
                rgba: &mut rgba,
                resolution,
            },
            &[Annotation::Highlight { region }],
        );

        let tinted = pixel(&rgba, resolution, 2, 2);
        assert_eq!(tinted[0], 255);
        assert!(tinted[2] < 200, "blue drops under yellow: {tinted:?}");
        assert_eq!(pixel(&rgba, resolution, 7, 7), [255; 4]);
    }

    #[test]
    fn marks_near_the_edge_are_clipped() {
        let (mut rgba, resolution) = white(10, 10);
        let marks = [
            Annotation::Arrow {
                from: ScreenPoint::new(0, 0),
                to: ScreenPoint::new(9, 9),
            },
            Annotation::Comment {
                at: ScreenPoint::new(9, 0),
                text: "edge".into(),
            },
        ];
        draw(
            &mut Canvas {
                rgba: &mut rgba,
                resolution,
            },
            &marks,
        );
        assert_eq!(pixel(&rgba, resolution, 9, 9)[..3], INK);
    }
}

use crate::raster::{self, Canvas};
use crate::{Annotation, Region, Resolution, Scale, ScreenshotError};
use std::sync::Arc;

/// The output's pixels as tightly packed RGBA, row by row from the top-left corner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    resolution: Resolution,
    rgba: Arc<Vec<u8>>,
}

impl Screenshot {
    const BYTES_PER_PIXEL: usize = 4;

    /// # Errors
    /// Returns [`ScreenshotError::WrongLength`] if `rgba` is not exactly
    /// `width * height * 4` bytes.
    pub fn new(resolution: Resolution, rgba: Vec<u8>) -> Result<Self, ScreenshotError> {
        let expected = Self::byte_len(resolution);
        if rgba.len() != expected {
            return Err(ScreenshotError::WrongLength {
                width: resolution.width(),
                height: resolution.height(),
                expected,
                actual: rgba.len(),
            });
        }
        Ok(Self {
            resolution,
            rgba: Arc::new(rgba),
        })
    }

    #[must_use]
    pub const fn resolution(&self) -> Resolution {
        self.resolution
    }

    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The RGBA value at `(x, y)`, or `None` if the point is outside the output.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.resolution.width() || y >= self.resolution.height() {
            return None;
        }
        let index = self.offset(x, y);
        self.rgba[index..index + Self::BYTES_PER_PIXEL]
            .try_into()
            .ok()
    }

    /// The part of the screenshot inside `region`.
    ///
    /// # Errors
    /// Returns [`ScreenshotError::RegionOutside`] if `region` does not fit in the screenshot.
    pub fn crop(&self, region: Region) -> Result<Self, ScreenshotError> {
        if !region.fits_in(self.resolution) {
            return Err(ScreenshotError::RegionOutside {
                region,
                width: self.resolution.width(),
                height: self.resolution.height(),
            });
        }
        let row_len = region.size().width() as usize * Self::BYTES_PER_PIXEL;
        let mut rgba = Vec::with_capacity(row_len * region.size().height() as usize);
        for y in region.origin().y()..region.origin().y() + region.size().height() {
            let start = self.offset(region.origin().x(), y);
            rgba.extend_from_slice(&self.rgba[start..start + row_len]);
        }
        Self::new(region.size(), rgba)
    }

    /// The screenshot shrunk by `scale`, averaging the pixels each output pixel covers.
    #[must_use]
    pub fn downscale(&self, scale: Scale) -> Self {
        if scale == Scale::FULL {
            return self.clone();
        }
        let size = scale.apply(self.resolution);
        let mut rgba = Vec::with_capacity(Self::byte_len(size));
        for y in 0..size.height() {
            let rows = source_span(y, size.height(), self.resolution.height());
            for x in 0..size.width() {
                let columns = source_span(x, size.width(), self.resolution.width());
                rgba.extend_from_slice(&self.average(&columns, &rows));
            }
        }
        Self {
            resolution: size,
            rgba: Arc::new(rgba),
        }
    }

    /// A copy with `annotations` drawn over it.
    #[must_use]
    pub fn annotated(&self, annotations: &[Annotation]) -> Self {
        if annotations.is_empty() {
            return self.clone();
        }
        let mut rgba = self.rgba.as_ref().clone();
        let mut canvas = Canvas {
            rgba: &mut rgba,
            resolution: self.resolution,
        };
        raster::draw(&mut canvas, annotations);
        Self {
            resolution: self.resolution,
            rgba: Arc::new(rgba),
        }
    }

    /// Composite the cursor onto the same immutable pixels used for checkpoints.
    #[must_use]
    pub fn with_cursor(&self, tip: crate::ScreenPoint) -> Self {
        let mut image = self.clone();
        crate::cursor::draw(
            Arc::make_mut(&mut image.rgba).as_mut_slice(),
            self.resolution,
            tip,
        );
        image
    }

    /// How many pixels differ from `other`, or `None` if the sizes differ.
    #[must_use]
    pub fn changed_pixels(&self, other: &Self) -> Option<usize> {
        if Arc::ptr_eq(&self.rgba, &other.rgba) {
            return Some(0);
        }
        if self.resolution != other.resolution {
            return None;
        }
        let pixels = self.rgba.chunks_exact(Self::BYTES_PER_PIXEL);
        let other_pixels = other.rgba.chunks_exact(Self::BYTES_PER_PIXEL);
        Some(pixels.zip(other_pixels).filter(|(a, b)| a != b).count())
    }

    fn average(&self, columns: &std::ops::Range<u32>, rows: &std::ops::Range<u32>) -> [u8; 4] {
        let mut sums = [0_u64; 4];
        for y in rows.clone() {
            for x in columns.clone() {
                let start = self.offset(x, y);
                let pixel = &self.rgba[start..start + Self::BYTES_PER_PIXEL];
                sums.iter_mut()
                    .zip(pixel)
                    .for_each(|(sum, &v)| *sum += u64::from(v));
            }
        }
        let count = u64::from(columns.end - columns.start) * u64::from(rows.end - rows.start);
        sums.map(|sum| u8::try_from(sum / count.max(1)).unwrap_or(u8::MAX))
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        (y as usize * self.resolution.width() as usize + x as usize) * Self::BYTES_PER_PIXEL
    }

    fn byte_len(resolution: Resolution) -> usize {
        resolution.width() as usize * resolution.height() as usize * Self::BYTES_PER_PIXEL
    }
}

/// The source pixels covered by output pixel `index` when `source` pixels shrink to
/// `target`. Never empty.
fn source_span(index: u32, target: u32, source: u32) -> std::ops::Range<u32> {
    let scaled = |i: u32| u32::try_from(u64::from(i) * u64::from(source) / u64::from(target));
    let start = scaled(index).unwrap_or(source - 1);
    let end = scaled(index + 1).unwrap_or(source);
    start..end.max(start + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScreenPoint;

    fn two_by_one() -> Screenshot {
        let res = Resolution::new(2, 1).unwrap();
        Screenshot::new(res, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap()
    }

    #[test]
    fn reads_pixels_row_major() {
        let shot = two_by_one();
        assert_eq!(shot.pixel(0, 0), Some([1, 2, 3, 4]));
        assert_eq!(shot.pixel(1, 0), Some([5, 6, 7, 8]));
    }

    #[test]
    fn pixel_outside_output_is_none() {
        let shot = two_by_one();
        assert_eq!(shot.pixel(2, 0), None);
        assert_eq!(shot.pixel(0, 1), None);
    }

    fn halves() -> Screenshot {
        // 4x2: left half black, right half white.
        let res = Resolution::new(4, 2).unwrap();
        let row = [[0, 0, 0, 255], [0, 0, 0, 255], [255; 4], [255; 4]].concat();
        Screenshot::new(res, [row.clone(), row].concat()).unwrap()
    }

    #[test]
    fn crop_takes_the_region() {
        let region = Region::new(ScreenPoint::new(1, 0), Resolution::new(2, 2).unwrap());
        let cropped = halves().crop(region).unwrap();
        assert_eq!(cropped.resolution(), Resolution::new(2, 2).unwrap());
        assert_eq!(cropped.pixel(0, 1), Some([0, 0, 0, 255]));
        assert_eq!(cropped.pixel(1, 1), Some([255; 4]));
    }

    #[test]
    fn crop_rejects_regions_outside() {
        let region = Region::new(ScreenPoint::new(3, 0), Resolution::new(2, 2).unwrap());
        assert!(halves().crop(region).is_err());
    }

    #[test]
    fn downscale_averages_covered_pixels() {
        let half = halves().downscale(Scale::new(0.5).unwrap());
        assert_eq!(half.resolution(), Resolution::new(2, 1).unwrap());
        assert_eq!(half.pixel(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(half.pixel(1, 0), Some([255; 4]));

        let quarter = halves().downscale(Scale::new(0.25).unwrap());
        assert_eq!(quarter.pixel(0, 0), Some([127, 127, 127, 255]));
    }

    #[test]
    fn counts_changed_pixels() {
        let before = two_by_one();
        let res = Resolution::new(2, 1).unwrap();
        let after = Screenshot::new(res, vec![1, 2, 3, 4, 0, 0, 0, 0]).unwrap();
        assert_eq!(before.changed_pixels(&before), Some(0));
        assert_eq!(before.changed_pixels(&after), Some(1));
        assert_eq!(before.changed_pixels(&halves()), None);
    }

    #[test]
    fn rejects_wrong_length() {
        let res = Resolution::new(2, 2).unwrap();
        assert!(Screenshot::new(res, vec![0; 4]).is_err());
    }
}

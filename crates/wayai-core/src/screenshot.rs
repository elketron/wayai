use crate::{Resolution, ScreenshotError};

/// The output's pixels as tightly packed RGBA, row by row from the top-left corner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    resolution: Resolution,
    rgba: Vec<u8>,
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
        Ok(Self { resolution, rgba })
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
        let index =
            (y as usize * self.resolution.width() as usize + x as usize) * Self::BYTES_PER_PIXEL;
        self.rgba[index..index + Self::BYTES_PER_PIXEL]
            .try_into()
            .ok()
    }

    fn byte_len(resolution: Resolution) -> usize {
        resolution.width() as usize * resolution.height() as usize * Self::BYTES_PER_PIXEL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn rejects_wrong_length() {
        let res = Resolution::new(2, 2).unwrap();
        assert!(Screenshot::new(res, vec![0; 4]).is_err());
    }
}

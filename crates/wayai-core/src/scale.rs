use crate::{Resolution, ScaleError};

/// A screenshot downscale factor in `MIN..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale(f64);

impl Scale {
    pub const MIN: f64 = 0.05;
    pub const FULL: Self = Self(1.0);

    /// # Errors
    /// Returns [`ScaleError::OutOfRange`] unless `factor` is in `MIN..=1.0`.
    pub fn new(factor: f64) -> Result<Self, ScaleError> {
        if !(Self::MIN..=1.0).contains(&factor) {
            return Err(ScaleError::OutOfRange(factor));
        }
        Ok(Self(factor))
    }

    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }

    /// `resolution` shrunk by this factor, rounded, never below 1x1.
    ///
    /// # Panics
    /// Never: each scaled side lies between 1 and the original side.
    #[must_use]
    pub fn apply(self, resolution: Resolution) -> Resolution {
        let side = |value: u32| scale_side(value, self.0);
        Resolution::new(side(resolution.width()), side(resolution.height()))
            .expect("a scaled side is in 1..=the original side, which is in range")
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "factor is in MIN..=1.0, so the result is in 0..=value and fits in u32"
)]
fn scale_side(value: u32, factor: f64) -> u32 {
    ((f64::from(value) * factor).round() as u32).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_out_of_range() {
        assert!(Scale::new(0.0).is_err());
        assert!(Scale::new(1.5).is_err());
        assert!(Scale::new(f64::NAN).is_err());
        assert!(Scale::new(1.0).is_ok());
    }

    #[test]
    fn applies_with_rounding_and_a_floor_of_one() {
        let res = Resolution::new(1280, 3).unwrap();
        assert_eq!(
            Scale::new(0.5).unwrap().apply(res),
            Resolution::new(640, 2).unwrap()
        );
        assert_eq!(
            Scale::new(0.05).unwrap().apply(res),
            Resolution::new(64, 1).unwrap()
        );
    }
}

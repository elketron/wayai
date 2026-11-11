use std::fmt;
use std::str::FromStr;

use crate::{Resolution, ResolutionError};

/// A screen size a running app may be switched to (`set_resolution`, the viewer's Fit):
/// from 320x200 up to 3840x2160, both sides even. Narrower than [`Resolution`], because the
/// size comes from a browser window or an agent while the app runs and must stay sane for
/// any app and any encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RuntimeResolution(Resolution);

impl RuntimeResolution {
    pub const MIN_WIDTH: u32 = 320;
    pub const MIN_HEIGHT: u32 = 200;
    pub const MAX_WIDTH: u32 = 3840;
    pub const MAX_HEIGHT: u32 = 2160;

    /// # Errors
    /// Returns [`ResolutionError::NotForRunningApp`] if a side is odd or outside the bounds.
    pub fn new(width: u32, height: u32) -> Result<Self, ResolutionError> {
        let fits =
            |side: u32, min: u32, max: u32| side.is_multiple_of(2) && (min..=max).contains(&side);
        if !fits(width, Self::MIN_WIDTH, Self::MAX_WIDTH)
            || !fits(height, Self::MIN_HEIGHT, Self::MAX_HEIGHT)
        {
            return Err(ResolutionError::NotForRunningApp { width, height });
        }
        Ok(Self(Resolution::new(width, height)?))
    }

    /// The nearest allowed size at or below `width` x `height`: each side rounded down to
    /// an even number, then kept within the bounds.
    ///
    /// # Panics
    /// Never: the bounds are even, so the result is always allowed.
    #[must_use]
    pub fn clamped(width: u32, height: u32) -> Self {
        let side = |value: u32, min: u32, max: u32| (value & !1).clamp(min, max);
        let width = side(width, Self::MIN_WIDTH, Self::MAX_WIDTH);
        let height = side(height, Self::MIN_HEIGHT, Self::MAX_HEIGHT);
        Self::new(width, height).expect("even sides clamped to even bounds are allowed")
    }

    #[must_use]
    pub const fn get(self) -> Resolution {
        self.0
    }
}

impl FromStr for RuntimeResolution {
    type Err = ResolutionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.parse::<Resolution>() {
            Ok(size) => Self::new(size.width(), size.height()),
            Err(ResolutionError::OutOfRange { width, height, .. }) => {
                Err(ResolutionError::NotForRunningApp { width, height })
            }
            Err(err) => Err(err),
        }
    }
}

impl fmt::Display for RuntimeResolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_even_sizes_within_the_bounds() {
        for (width, height) in [(320, 200), (1920, 1080), (3840, 2160), (1876, 1222)] {
            let size = RuntimeResolution::new(width, height).unwrap();
            assert_eq!(size.get(), Resolution::new(width, height).unwrap());
        }
    }

    #[test]
    fn refuses_odd_and_out_of_bounds_sizes() {
        for (width, height) in [
            (1921, 1080),
            (1920, 1081),
            (318, 200),
            (320, 198),
            (3842, 2160),
            (3840, 2162),
            (0, 0),
        ] {
            assert_eq!(
                RuntimeResolution::new(width, height),
                Err(ResolutionError::NotForRunningApp { width, height })
            );
        }
    }

    #[test]
    fn clamping_rounds_down_to_even_and_keeps_within_the_bounds() {
        let size = |w, h| RuntimeResolution::clamped(w, h).get().to_string();
        assert_eq!(size(1877, 1223), "1876x1222");
        assert_eq!(size(1876, 1222), "1876x1222");
        assert_eq!(size(10, 3), "320x200");
        assert_eq!(size(9999, 9999), "3840x2160");
        assert_eq!(size(321, 201), "320x200");
    }

    #[test]
    fn parses_and_explains_the_bounds() {
        assert_eq!(
            "1920x1080"
                .parse::<RuntimeResolution>()
                .unwrap()
                .to_string(),
            "1920x1080"
        );
        let err = "9000x100".parse::<RuntimeResolution>().unwrap_err();
        assert_eq!(
            err,
            ResolutionError::NotForRunningApp {
                width: 9000,
                height: 100
            }
        );
        assert!(err.to_string().contains("3840x2160"), "{err}");
        assert!(matches!(
            "big".parse::<RuntimeResolution>(),
            Err(ResolutionError::Malformed(_))
        ));
    }
}

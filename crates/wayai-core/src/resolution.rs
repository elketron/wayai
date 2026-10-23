use std::fmt;
use std::str::FromStr;

use crate::ResolutionError;

/// Size of the virtual output in pixels. Always within `1..=MAX_SIDE` on both sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Resolution {
    width: u32,
    height: u32,
}

impl Resolution {
    pub const MAX_SIDE: u32 = 8192;
    pub const DEFAULT: Self = Self {
        width: 1280,
        height: 800,
    };

    /// # Errors
    /// Returns [`ResolutionError::OutOfRange`] if either side is 0 or above [`Self::MAX_SIDE`].
    pub fn new(width: u32, height: u32) -> Result<Self, ResolutionError> {
        let valid = |side: u32| (1..=Self::MAX_SIDE).contains(&side);
        if !valid(width) || !valid(height) {
            return Err(ResolutionError::OutOfRange {
                width,
                height,
                max: Self::MAX_SIDE,
            });
        }
        Ok(Self { width, height })
    }

    #[must_use]
    pub const fn width(self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(self) -> u32 {
        self.height
    }
}

impl Default for Resolution {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl FromStr for Resolution {
    type Err = ResolutionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let malformed = || ResolutionError::Malformed(s.to_owned());
        let (width, height) = s.split_once('x').ok_or_else(malformed)?;
        let width = width.trim().parse().map_err(|_| malformed())?;
        let height = height.trim().parse().map_err(|_| malformed())?;
        Self::new(width, height)
    }
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_width_x_height() {
        assert_eq!("1024x768".parse(), Resolution::new(1024, 768));
    }

    #[test]
    fn display_round_trips() {
        let res = Resolution::DEFAULT;
        assert_eq!(res.to_string().parse(), Ok(res));
    }

    #[test]
    fn rejects_malformed() {
        assert!(matches!(
            "1280*800".parse::<Resolution>(),
            Err(ResolutionError::Malformed(_))
        ));
    }

    #[test]
    fn rejects_zero_and_oversized() {
        assert!(Resolution::new(0, 800).is_err());
        assert!(Resolution::new(1280, Resolution::MAX_SIDE + 1).is_err());
    }
}

use std::fmt;

use crate::{Resolution, ScreenPoint};

/// A rectangle on the output: top-left corner and size, in output pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Region {
    origin: ScreenPoint,
    size: Resolution,
}

impl Region {
    #[must_use]
    pub const fn new(origin: ScreenPoint, size: Resolution) -> Self {
        Self { origin, size }
    }

    #[must_use]
    pub const fn origin(self) -> ScreenPoint {
        self.origin
    }

    #[must_use]
    pub const fn size(self) -> Resolution {
        self.size
    }

    /// Whether the whole region lies within an output of `resolution`.
    #[must_use]
    pub fn fits_in(self, resolution: Resolution) -> bool {
        let right = u64::from(self.origin.x()) + u64::from(self.size.width());
        let bottom = u64::from(self.origin.y()) + u64::from(self.size.height());
        right <= u64::from(resolution.width()) && bottom <= u64::from(resolution.height())
    }
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.size, self.origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_up_to_the_edge() {
        let output = Resolution::new(10, 10).unwrap();
        let size = Resolution::new(4, 4).unwrap();
        assert!(Region::new(ScreenPoint::new(6, 6), size).fits_in(output));
        assert!(!Region::new(ScreenPoint::new(7, 6), size).fits_in(output));
    }
}

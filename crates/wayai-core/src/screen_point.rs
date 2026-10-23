use std::fmt;

use crate::Resolution;

/// A pixel position on the output, origin top-left. The same space as screenshot pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScreenPoint {
    x: u32,
    y: u32,
}

impl ScreenPoint {
    #[must_use]
    pub const fn new(x: u32, y: u32) -> Self {
        Self { x, y }
    }

    #[must_use]
    pub const fn x(self) -> u32 {
        self.x
    }

    #[must_use]
    pub const fn y(self) -> u32 {
        self.y
    }

    #[must_use]
    pub const fn is_within(self, resolution: Resolution) -> bool {
        self.x < resolution.width() && self.y < resolution.height()
    }
}

impl fmt::Display for ScreenPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {})", self.x, self.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn within_excludes_the_far_edges() {
        let res = Resolution::new(10, 5).unwrap();
        assert!(ScreenPoint::new(9, 4).is_within(res));
        assert!(!ScreenPoint::new(10, 4).is_within(res));
        assert!(!ScreenPoint::new(9, 5).is_within(res));
    }
}

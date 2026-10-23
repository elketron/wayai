use std::time::Duration;

use crate::{FingerPath, ScreenPoint, TouchError};

/// A touch gesture: 1 to [`Self::MAX_FINGERS`] fingers touch down together, move in a
/// straight line to their end points over `duration`, and lift together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TouchGesture {
    fingers: Vec<FingerPath>,
    duration: Duration,
}

impl TouchGesture {
    pub const MAX_FINGERS: usize = 10;
    pub const MAX_DURATION: Duration = Duration::from_secs(10);
    /// How long a tap holds the finger down.
    pub const TAP: Duration = Duration::from_millis(50);

    /// # Errors
    /// No fingers, more than [`Self::MAX_FINGERS`], or longer than [`Self::MAX_DURATION`].
    pub fn new(fingers: Vec<FingerPath>, duration: Duration) -> Result<Self, TouchError> {
        if fingers.is_empty() {
            return Err(TouchError::NoFingers);
        }
        if fingers.len() > Self::MAX_FINGERS {
            return Err(TouchError::TooManyFingers {
                count: fingers.len(),
                max: Self::MAX_FINGERS,
            });
        }
        if duration > Self::MAX_DURATION {
            return Err(TouchError::TooLong {
                ms: duration.as_millis(),
                max_ms: Self::MAX_DURATION.as_millis(),
            });
        }
        Ok(Self { fingers, duration })
    }

    /// One finger down and up at `at`.
    #[must_use]
    pub fn tap(at: ScreenPoint) -> Self {
        Self {
            fingers: vec![FingerPath { from: at, to: at }],
            duration: Self::TAP,
        }
    }

    /// One finger sliding from `from` to `to`.
    ///
    /// # Errors
    /// `duration` is longer than [`Self::MAX_DURATION`].
    pub fn swipe(
        from: ScreenPoint,
        to: ScreenPoint,
        duration: Duration,
    ) -> Result<Self, TouchError> {
        Self::new(vec![FingerPath { from, to }], duration)
    }

    /// Two fingers on a horizontal line through `center`, `from_distance` pixels apart,
    /// moving to `to_distance` apart: wider zooms in, narrower zooms out.
    ///
    /// # Errors
    /// A finger would start or end left of the screen, or the gesture is too long.
    pub fn pinch(
        center: ScreenPoint,
        from_distance: u32,
        to_distance: u32,
        duration: Duration,
    ) -> Result<Self, TouchError> {
        let half = from_distance.max(to_distance).div_ceil(2);
        if half > center.x() {
            return Err(TouchError::PinchOffScreen {
                x: center.x(),
                distance: from_distance.max(to_distance),
            });
        }
        let at = |offset: i64| {
            let x = i64::from(center.x()) + offset;
            ScreenPoint::new(u32::try_from(x).unwrap_or(0), center.y())
        };
        let (from_half, to_half) = (i64::from(from_distance / 2), i64::from(to_distance / 2));
        let fingers = vec![
            FingerPath {
                from: at(-from_half),
                to: at(-to_half),
            },
            FingerPath {
                from: at(from_half),
                to: at(to_half),
            },
        ];
        Self::new(fingers, duration)
    }

    #[must_use]
    pub fn fingers(&self) -> &[FingerPath] {
        &self.fingers
    }

    #[must_use]
    pub const fn duration(&self) -> Duration {
        self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinch_places_two_fingers_around_the_center() {
        let pinch = TouchGesture::pinch(
            ScreenPoint::new(100, 50),
            40,
            120,
            Duration::from_millis(400),
        )
        .unwrap();

        let ends: Vec<(u32, u32)> = pinch
            .fingers()
            .iter()
            .map(|f| (f.from.x(), f.to.x()))
            .collect();
        assert_eq!(ends, [(80, 40), (120, 160)]);
    }

    #[test]
    fn gestures_are_validated() {
        let at = ScreenPoint::new(10, 10);
        assert_eq!(
            TouchGesture::new(Vec::new(), Duration::ZERO),
            Err(TouchError::NoFingers)
        );
        let eleven = vec![FingerPath { from: at, to: at }; 11];
        assert!(matches!(
            TouchGesture::new(eleven, Duration::ZERO),
            Err(TouchError::TooManyFingers { count: 11, .. })
        ));
        assert!(TouchGesture::swipe(at, at, Duration::from_secs(11)).is_err());
        assert!(matches!(
            TouchGesture::pinch(at, 10, 40, Duration::ZERO),
            Err(TouchError::PinchOffScreen { .. })
        ));
    }
}

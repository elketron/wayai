use crate::ScreenPoint;

/// One finger of a touch gesture: where it touches down and where it lifts. A finger that
/// does not move (`from == to`) taps or holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FingerPath {
    pub from: ScreenPoint,
    pub to: ScreenPoint,
}

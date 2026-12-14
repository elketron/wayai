use crate::{MouseButton, PhysicalKey, ScreenPoint};

/// One input event from the person driving the app in the viewer. Unlike the agent's
/// [`crate::InputAction`]s these are single device events, so a drag is a press, motion
/// and a release arriving separately, and keys are held for as long as the person holds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonInput {
    /// The pointer is now at this output pixel.
    Move {
        to: ScreenPoint,
    },
    Button {
        button: MouseButton,
        pressed: bool,
    },
    /// Wheel steps at the pointer. Positive `dy` scrolls down, positive `dx` right.
    Wheel {
        dx: i32,
        dy: i32,
    },
    Key {
        key: PhysicalKey,
        pressed: bool,
    },
}

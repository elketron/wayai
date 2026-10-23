use crate::{KeyCombo, ScreenPoint, TouchGesture};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Held while the main key of a [`KeyCombo`] is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Modifier {
    Ctrl,
    Shift,
    Alt,
    Super,
}

/// One input action by the agent. Points are in output pixels, the same space as screenshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputAction {
    Move {
        to: ScreenPoint,
    },
    Click {
        at: ScreenPoint,
        button: MouseButton,
    },
    DoubleClick {
        at: ScreenPoint,
        button: MouseButton,
    },
    /// Press at `from`, move to `to` in small steps, release.
    Drag {
        from: ScreenPoint,
        to: ScreenPoint,
        button: MouseButton,
    },
    /// Scroll by wheel steps at `at`. Positive `dy` scrolls down, positive `dx` right.
    Scroll {
        at: ScreenPoint,
        dx: i32,
        dy: i32,
    },
    /// Press and release a key, holding its modifiers.
    Key {
        combo: KeyCombo,
    },
    /// Type text as key presses.
    TypeText {
        text: String,
    },
    /// A touch gesture on the touchscreen: taps, swipes, pinches.
    Touch(TouchGesture),
}

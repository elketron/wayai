use smithay::input::keyboard::Keycode;

/// Where a keysym lives on the agent keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPosition {
    pub code: Keycode,
    /// Whether Shift must be held to reach the keysym.
    pub shift: bool,
}

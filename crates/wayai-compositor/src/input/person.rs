//! The person's input from the viewer. Each event is injected as it arrives, directly:
//! there is no gliding, so a drag is exactly the presses and motions the person makes.

use wayai_core::{CommandError, PersonInput};

use super::{keyboard, pointer};
use crate::state::State;

/// Applies one event from the person on the shared pointer and keyboard.
pub fn apply(state: &mut State, input: PersonInput) -> Result<(), CommandError> {
    if !super::queue::driven(state) {
        return Err(CommandError::DriveInactive);
    }
    match input {
        PersonInput::Move { to } => pointer::jump(state, to),
        PersonInput::Button { button, pressed } => {
            pointer::button(state, button, pressed);
            Ok(())
        }
        PersonInput::Wheel { dx, dy } => {
            pointer::wheel(state, dx, dy);
            Ok(())
        }
        PersonInput::Key { key, pressed } => keyboard::physical(state, key, pressed),
    }
}

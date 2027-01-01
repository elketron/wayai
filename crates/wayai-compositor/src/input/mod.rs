//! Injects the agent's input into the agent seat. Nothing here reads or moves the host's
//! real devices.

mod generated_keymap;
mod key_lookup;
mod key_position;
mod keyboard;
mod person;
mod pointer;
mod queue;
mod surface_at;
mod touch;

pub use key_lookup::KeyLookup;
pub use person::apply as apply_person;
pub use queue::{InputQueue, begin_drive, cancel, enqueue};
use queue::{complete, later};
use smithay::input::keyboard::XkbConfig;
use wayai_core::InputAction;

use crate::state::State;

/// The agent keyboard's layout. Fixed, so key names and typed text never depend on the host.
pub fn xkb_config() -> XkbConfig<'static> {
    XkbConfig {
        layout: "us",
        ..XkbConfig::default()
    }
}

/// The queue retains the reply across timer callbacks until `complete`.
fn apply(state: &mut State, action: InputAction) {
    match action {
        InputAction::TypeText { text } => keyboard::type_text(state, &text),
        InputAction::Key { combo } => {
            let result = keyboard::press_combo(state, &combo);
            complete(state, result);
        }
        InputAction::Touch(gesture) => touch::perform(state, &gesture),
        pointer_action => pointer::perform(state, &pointer_action),
    }
}

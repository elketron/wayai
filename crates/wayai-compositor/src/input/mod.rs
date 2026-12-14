//! Injects the agent's input into the agent seat. Nothing here reads or moves the host's
//! real devices.

mod generated_keymap;
mod key_lookup;
mod key_position;
mod keyboard;
mod person;
mod pointer;
mod surface_at;
mod touch;

pub use key_lookup::KeyLookup;
pub use person::apply as apply_person;
use smithay::input::keyboard::XkbConfig;
use wayai_core::{InputAction, Reply};

use crate::state::State;

/// The agent keyboard's layout. Fixed, so key names and typed text never depend on the host.
pub fn xkb_config() -> XkbConfig<'static> {
    XkbConfig {
        layout: "us",
        ..XkbConfig::default()
    }
}

/// Applies `action` and answers `reply` once it is done. Pointer actions and some typed
/// text play out over several event loop turns, so the reply may come after this returns.
pub fn apply(state: &mut State, action: InputAction, reply: Reply<()>) {
    match action {
        InputAction::TypeText { text } => keyboard::type_text(state, &text, reply),
        // The requester may have given up waiting.
        InputAction::Key { combo } => drop(reply.send(keyboard::press_combo(state, &combo))),
        InputAction::Touch(gesture) => touch::perform(state, &gesture, reply),
        pointer_action => pointer::perform(state, &pointer_action, reply),
    }
}

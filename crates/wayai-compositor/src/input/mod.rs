//! Injects the agent's input into the agent seat. Nothing here reads or moves the host's
//! real devices.

mod generated_keymap;
mod key_lookup;
mod key_position;
mod keyboard;
mod pointer;

pub use key_lookup::KeyLookup;
use smithay::input::keyboard::XkbConfig;
use wayai_core::{CommandError, InputAction};

use crate::state::State;

/// The agent keyboard's layout. Fixed, so key names and typed text never depend on the host.
pub fn xkb_config() -> XkbConfig<'static> {
    XkbConfig {
        layout: "us",
        ..XkbConfig::default()
    }
}

pub fn apply(state: &mut State, action: InputAction) -> Result<(), CommandError> {
    match action {
        InputAction::Move { to } => pointer::move_to(state, to),
        InputAction::Click { at, button } => pointer::click(state, at, button, 1),
        InputAction::DoubleClick { at, button } => pointer::click(state, at, button, 2),
        InputAction::Drag { from, to, button } => pointer::drag(state, from, to, button),
        InputAction::Scroll { at, dx, dy } => pointer::scroll(state, at, dx, dy),
        InputAction::Key { combo } => keyboard::press_combo(state, &combo),
        InputAction::TypeText { text } => keyboard::type_text(state, &text),
    }
}

//! Injects the agent's input into the agent seat. Nothing here reads or moves the host's
//! real devices.

mod generated_keymap;
mod key_lookup;
mod key_position;
mod keyboard;
mod pointer;

pub use key_lookup::KeyLookup;
use smithay::input::keyboard::XkbConfig;
use wayai_core::{CommandError, InputAction, Reply};

use crate::state::State;

/// The agent keyboard's layout. Fixed, so key names and typed text never depend on the host.
pub fn xkb_config() -> XkbConfig<'static> {
    XkbConfig {
        layout: "us",
        ..XkbConfig::default()
    }
}

/// Applies `action` and answers `reply`. Typed text that needs several generated keymaps
/// finishes later, on the event loop, so the reply may come after this returns.
pub fn apply(state: &mut State, action: InputAction, reply: Reply<()>) {
    if let InputAction::TypeText { text } = action {
        keyboard::type_text(state, &text, reply);
        return;
    }
    // The requester may have given up waiting.
    let _ = reply.send(apply_now(state, action));
}

fn apply_now(state: &mut State, action: InputAction) -> Result<(), CommandError> {
    match action {
        InputAction::Move { to } => pointer::move_to(state, to),
        InputAction::Click { at, button } => pointer::click(state, at, button, 1),
        InputAction::DoubleClick { at, button } => pointer::click(state, at, button, 2),
        InputAction::Drag { from, to, button } => pointer::drag(state, from, to, button),
        InputAction::Scroll { at, dx, dy } => pointer::scroll(state, at, dx, dy),
        InputAction::Key { combo } => keyboard::press_combo(state, &combo),
        InputAction::TypeText { .. } => unreachable!("typed text is handled in `apply`"),
    }
}

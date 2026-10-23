use smithay::backend::input::KeyState;
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, xkb};
use smithay::utils::SERIAL_COUNTER;
use wayai_core::{CommandError, KeyCombo, Modifier};

use super::key_position::KeyPosition;
use crate::state::State;

/// Common names agents use that are not xkb keysym names.
const ALIASES: [(&str, &str); 6] = [
    ("enter", "Return"),
    ("esc", "Escape"),
    ("del", "Delete"),
    ("backspace", "BackSpace"),
    ("pageup", "Prior"),
    ("pagedown", "Next"),
];

pub fn press_combo(state: &mut State, combo: &KeyCombo) -> Result<(), CommandError> {
    let keysym = keysym_from_name(combo.key())
        .ok_or_else(|| CommandError::UnknownKey(combo.key().to_owned()))?;
    let position = state
        .keys
        .find(keysym)
        .ok_or_else(|| CommandError::UnknownKey(combo.key().to_owned()))?;

    let mut held: Vec<Keycode> = combo
        .modifiers()
        .iter()
        .map(|&m| modifier_code(m))
        .collect();
    if position.shift && !combo.modifiers().contains(&Modifier::Shift) {
        held.push(modifier_code(Modifier::Shift));
    }
    tap_with(state, &held, position.code);
    Ok(())
}

/// Types `text` key by key. Checks every character first, so either all of it is typed or
/// none of it is.
pub fn type_text(state: &mut State, text: &str) -> Result<(), CommandError> {
    let positions: Vec<Option<KeyPosition>> = text
        .chars()
        .map(|c| state.keys.find(keysym_for_char(c)))
        .collect();
    let untypable: String = text
        .chars()
        .zip(&positions)
        .filter(|(_, position)| position.is_none())
        .map(|(c, _)| c)
        .collect();
    if !untypable.is_empty() {
        return Err(CommandError::UntypableText(untypable));
    }

    for position in positions.into_iter().flatten() {
        let held = if position.shift {
            vec![modifier_code(Modifier::Shift)]
        } else {
            Vec::new()
        };
        tap_with(state, &held, position.code);
    }
    Ok(())
}

/// Presses `held` in order, taps `code`, then releases `held` in reverse.
fn tap_with(state: &mut State, held: &[Keycode], code: Keycode) {
    for &modifier in held {
        send(state, modifier, KeyState::Pressed);
    }
    send(state, code, KeyState::Pressed);
    send(state, code, KeyState::Released);
    for &modifier in held.iter().rev() {
        send(state, modifier, KeyState::Released);
    }
}

fn send(state: &mut State, code: Keycode, key_state: KeyState) {
    let keyboard = state.keyboard.clone();
    let serial = SERIAL_COUNTER.next_serial();
    let time = state.event_time();
    keyboard.input::<(), _>(state, code, key_state, serial, time, |_, _, _| {
        FilterResult::Forward
    });
}

fn keysym_from_name(name: &str) -> Option<Keysym> {
    let name = ALIASES
        .iter()
        .find(|(alias, _)| alias.eq_ignore_ascii_case(name))
        .map_or(name, |(_, keysym)| keysym);
    [xkb::KEYSYM_NO_FLAGS, xkb::KEYSYM_CASE_INSENSITIVE]
        .into_iter()
        .map(|flags| xkb::keysym_from_name(name, flags))
        .find(|keysym| keysym.raw() != xkb::keysyms::KEY_NoSymbol)
}

fn keysym_for_char(c: char) -> Keysym {
    match c {
        '\n' => Keysym::Return,
        '\t' => Keysym::Tab,
        _ => xkb::utf32_to_keysym(u32::from(c)),
    }
}

/// Left-hand modifier keys, as xkb keycodes (evdev code + 8).
fn modifier_code(modifier: Modifier) -> Keycode {
    let evdev = match modifier {
        Modifier::Ctrl => 29,
        Modifier::Shift => 42,
        Modifier::Alt => 56,
        Modifier::Super => 125,
    };
    Keycode::new(evdev + 8)
}

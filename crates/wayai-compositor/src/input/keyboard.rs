use smithay::backend::input::KeyState;
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, xkb};
use smithay::utils::SERIAL_COUNTER;
use wayai_core::{CommandError, KeyCombo, Modifier};

use super::generated_keymap;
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

/// Types `text` key by key. Text the US layout covers is typed on it; otherwise the
/// keyboard briefly switches to a generated layout holding exactly the needed characters.
/// Every character is checked first, so either all of the text is typed or none of it is.
pub fn type_text(state: &mut State, text: &str) -> Result<(), CommandError> {
    let keysyms: Vec<Keysym> = text.chars().map(keysym_for_char).collect();
    let untypable: String = text
        .chars()
        .zip(&keysyms)
        .filter(|(_, keysym)| keysym.raw() == xkb::keysyms::KEY_NoSymbol)
        .map(|(c, _)| c)
        .collect();
    if !untypable.is_empty() {
        return Err(CommandError::UntypableText(untypable));
    }

    let positions: Option<Vec<KeyPosition>> = keysyms.iter().map(|&k| state.keys.find(k)).collect();
    match positions {
        Some(positions) => {
            type_on_layout(state, &positions);
            Ok(())
        }
        None => type_on_generated_keymap(state, &keysyms),
    }
}

fn type_on_layout(state: &mut State, positions: &[KeyPosition]) {
    for position in positions {
        let held = if position.shift {
            vec![modifier_code(Modifier::Shift)]
        } else {
            Vec::new()
        };
        tap_with(state, &held, position.code);
    }
}

fn type_on_generated_keymap(state: &mut State, keysyms: &[Keysym]) -> Result<(), CommandError> {
    let mut distinct: Vec<Keysym> = Vec::new();
    for &keysym in keysyms {
        if !distinct.contains(&keysym) {
            distinct.push(keysym);
        }
    }
    if distinct.len() > generated_keymap::MAX_KEYS {
        return Err(CommandError::TextTooVaried {
            distinct: distinct.len(),
            max: generated_keymap::MAX_KEYS,
        });
    }

    let keyboard = state.keyboard.clone();
    keyboard
        .set_keymap_from_string(state, generated_keymap::keymap_text(&distinct))
        .map_err(|err| CommandError::Keymap(err.to_string()))?;
    for keysym in keysyms {
        let index = distinct
            .iter()
            .position(|d| d == keysym)
            .expect("every keysym of the text is in `distinct`");
        tap_with(state, &[], generated_keymap::keycode(index));
    }
    let layout = state.keys.keymap_text().to_owned();
    keyboard
        .set_keymap_from_string(state, layout)
        .map_err(|err| CommandError::Keymap(err.to_string()))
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

/// The keysym that types `c`, or `NoSymbol` for control characters other than newline and
/// tab, which have no meaningful key.
fn keysym_for_char(c: char) -> Keysym {
    match c {
        '\n' => Keysym::Return,
        '\t' => Keysym::Tab,
        _ if c.is_control() => Keysym::NoSymbol,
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

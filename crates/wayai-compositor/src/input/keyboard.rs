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

/// Types `keysyms` in chunks, each on a generated keymap that fits the chunk's distinct
/// keysyms onto the spare keycodes, then switches back to the layout.
fn type_on_generated_keymap(state: &mut State, keysyms: &[Keysym]) -> Result<(), CommandError> {
    let spare = state.keys.spare_keycodes().to_vec();
    if spare.is_empty() {
        return Err(CommandError::Keymap(
            "the layout has no spare keycodes".to_owned(),
        ));
    }
    let keyboard = state.keyboard.clone();
    let mut rest = keysyms;
    while !rest.is_empty() {
        let (len, distinct) = next_chunk(rest, spare.len());
        let keymap = generated_keymap::keymap_text(&distinct, &spare);
        keyboard
            .set_keymap_from_string(state, keymap)
            .map_err(|err| CommandError::Keymap(err.to_string()))?;
        for keysym in &rest[..len] {
            let index = distinct
                .iter()
                .position(|d| d == keysym)
                .expect("every keysym of the chunk is in `distinct`");
            tap_with(state, &[], spare[index]);
        }
        rest = &rest[len..];
    }
    let layout = state.keys.keymap_text().to_owned();
    keyboard
        .set_keymap_from_string(state, layout)
        .map_err(|err| CommandError::Keymap(err.to_string()))
}

/// The longest prefix of `keysyms` with at most `capacity` distinct keysyms: its length and
/// those keysyms in order of first use.
fn next_chunk(keysyms: &[Keysym], capacity: usize) -> (usize, Vec<Keysym>) {
    let mut distinct = Vec::new();
    for (index, keysym) in keysyms.iter().enumerate() {
        if distinct.contains(keysym) {
            continue;
        }
        if distinct.len() == capacity {
            return (index, distinct);
        }
        distinct.push(*keysym);
    }
    (keysyms.len(), distinct)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_stop_before_exceeding_capacity() {
        let [a, b, c] = ['a', 'b', 'c'].map(keysym_for_char);
        let (len, distinct) = next_chunk(&[a, b, a, c, a], 2);
        assert_eq!((len, distinct), (3, vec![a, b]));
        let (len, distinct) = next_chunk(&[c, a], 2);
        assert_eq!((len, distinct), (2, vec![c, a]));
    }
}

use smithay::backend::input::KeyState;
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, xkb};
use std::collections::VecDeque;
use std::time::Duration;

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::SERIAL_COUNTER;
use wayai_core::{CommandError, KeyCombo, Modifier, PhysicalKey, Reply};

use super::generated_keymap;
use super::key_position::KeyPosition;
use crate::keyboard_focus::KeyboardFocus;
use crate::state::State;

/// Pause between chunks of text typed on different generated keymaps, so X11 clients have
/// fetched one keymap before the next replaces it.
const CHUNK_GAP: Duration = Duration::from_millis(50);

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
    use_layout(state)?;
    tap_with(state, &held, position.code);
    Ok(())
}

/// Presses or releases a physical key as the person's keyboard sends it. The layout is
/// put back first if a typed text left a generated keymap on the keyboard.
pub fn physical(state: &mut State, key: PhysicalKey, pressed: bool) -> Result<(), CommandError> {
    use_layout(state)?;
    let code = Keycode::new(u32::from(key.evdev()) + 8);
    let key_state = if pressed {
        KeyState::Pressed
    } else {
        KeyState::Released
    };
    send(state, code, key_state);
    Ok(())
}

/// Types `text` key by key and answers `reply` once done. Text the US layout covers is typed
/// on it; otherwise on generated keymaps holding exactly the needed characters. Every
/// character is checked first, so either all of the text is typed or none of it is.
pub fn type_text(state: &mut State, text: &str, reply: Reply<()>) {
    let keysyms: Vec<Keysym> = text.chars().map(keysym_for_char).collect();
    let untypable: String = text
        .chars()
        .zip(&keysyms)
        .filter(|(_, keysym)| keysym.raw() == xkb::keysyms::KEY_NoSymbol)
        .map(|(c, _)| c)
        .collect();
    if !untypable.is_empty() {
        let _ = reply.send(Err(CommandError::UntypableText(untypable)));
        return;
    }

    let positions: Option<Vec<KeyPosition>> = keysyms.iter().map(|&k| state.keys.find(k)).collect();
    let Some(positions) = positions else {
        let chunks = chunks(&keysyms, state.keys.spare_keycodes().len());
        if !focus_is_x11(state) || state.generated_keymap.is_none() {
            type_chunks(state, chunks, reply);
            return;
        }
        // Xwayland must take the layout back before our X11 mapping goes on top of it;
        // otherwise its late keymap reload would wipe that mapping.
        match use_layout(state) {
            Ok(()) => type_chunks_later(state, chunks, reply),
            Err(err) => drop(reply.send(Err(err))),
        }
        return;
    };
    let result = use_layout(state).map(|()| type_on_layout(state, &positions));
    let _ = reply.send(result);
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

/// Part of a text typed on one generated keymap.
struct Chunk {
    keysyms: Vec<Keysym>,
    /// The chunk's keysyms in order of first use; the i-th goes on the i-th spare keycode.
    distinct: Vec<Keysym>,
}

/// Types the first chunk now and the rest after [`CHUNK_GAP`] each, then answers `reply`.
fn type_chunks(state: &mut State, mut chunks: VecDeque<Chunk>, reply: Reply<()>) {
    let Some(chunk) = chunks.pop_front() else {
        let _ = reply.send(Ok(()));
        return;
    };
    if let Err(err) = type_chunk(state, &chunk) {
        let _ = reply.send(Err(err));
        return;
    }
    if chunks.is_empty() {
        let _ = reply.send(Ok(()));
        return;
    }
    type_chunks_later(state, chunks, reply);
}

/// Types `chunks` after [`CHUNK_GAP`], then answers `reply`.
fn type_chunks_later(state: &mut State, chunks: VecDeque<Chunk>, reply: Reply<()>) {
    let mut rest = Some((chunks, reply));
    let next = Timer::from_duration(CHUNK_GAP);
    let inserted = state.loop_handle.insert_source(next, move |_, (), data| {
        if let Some((chunks, reply)) = rest.take() {
            type_chunks(&mut data.state, chunks, reply);
        }
        TimeoutAction::Drop
    });
    if let Err(err) = inserted {
        tracing::error!(%err, "could not schedule the rest of the text");
    }
}

fn type_chunk(state: &mut State, chunk: &Chunk) -> Result<(), CommandError> {
    let spare = state.keys.spare_keycodes().to_vec();
    if focus_is_x11(state) {
        map_on_x11(state, &chunk.distinct, &spare)?;
    } else {
        use_generated(state, &chunk.distinct)?;
    }
    for keysym in &chunk.keysyms {
        let index = chunk
            .distinct
            .iter()
            .position(|d| d == keysym)
            .expect("every keysym of the chunk is in `distinct`");
        tap_with(state, &[], spare[index]);
    }
    Ok(())
}

/// Splits `keysyms` into runs of at most `capacity` distinct keysyms.
fn chunks(keysyms: &[Keysym], capacity: usize) -> VecDeque<Chunk> {
    let mut chunks = VecDeque::new();
    let mut rest = keysyms;
    while !rest.is_empty() {
        let (len, distinct) = next_chunk(rest, capacity.max(1));
        let keysyms = rest[..len].to_vec();
        chunks.push_back(Chunk { keysyms, distinct });
        rest = &rest[len..];
    }
    chunks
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

/// Switches the agent keyboard back to the layout, if it is on a generated keymap.
///
/// Switching back happens only when needed, never right after typing: X11 clients learn of a
/// keymap change by fetching the new table after the fact, so switching twice in a row
/// would let them read the second keymap while translating keys typed on the first.
fn use_layout(state: &mut State) -> Result<(), CommandError> {
    if state.generated_keymap.take().is_none() {
        return Ok(());
    }
    let layout = state.keys.keymap_text().to_owned();
    set_keymap(state, layout)
}

/// Switches the agent keyboard to a generated keymap with `distinct` on the spare keycodes.
fn use_generated(state: &mut State, distinct: &[Keysym]) -> Result<(), CommandError> {
    if state.generated_keymap.as_deref() == Some(distinct) {
        return Ok(());
    }
    let keymap = generated_keymap::keymap_text(distinct, state.keys.spare_keycodes());
    set_keymap(state, keymap)?;
    state.generated_keymap = Some(distinct.to_vec());
    Ok(())
}

/// Puts `distinct` on the spare keycodes in the X server's own mapping. X11 apps read that
/// mapping, which Xwayland does not reliably update from a Wayland keymap change.
fn map_on_x11(
    state: &mut State,
    distinct: &[Keysym],
    spare: &[Keycode],
) -> Result<(), CommandError> {
    let clients = state
        .x11_clients
        .as_mut()
        .ok_or_else(|| CommandError::Keymap("Xwayland is not running".to_owned()))?;
    let keycodes: Vec<u8> = spare
        .iter()
        .map(|code| u8::try_from(code.raw()).expect("spare keycodes are at most 255"))
        .collect();
    let keysyms: Vec<u32> = distinct.iter().map(|keysym| keysym.raw()).collect();
    clients
        .set_keysyms(&keycodes, &keysyms)
        .map_err(CommandError::Keymap)
}

fn focus_is_x11(state: &State) -> bool {
    matches!(state.keyboard.current_focus(), Some(KeyboardFocus::X11(_)))
}

fn set_keymap(state: &mut State, keymap: String) -> Result<(), CommandError> {
    if state.keys.spare_keycodes().is_empty() {
        return Err(CommandError::Keymap(
            "the layout has no spare keycodes".to_owned(),
        ));
    }
    let keyboard = state.keyboard.clone();
    keyboard
        .set_keymap_from_string(state, keymap)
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

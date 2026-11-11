use std::collections::HashSet;

use wayai_core::{MouseButton, PersonInput, PhysicalKey};

/// The keys and buttons one viewer holds down. Filters out presses of what is already held
/// (browser auto-repeat) and releases of what is not, and lists what to release when the
/// person stops driving or goes away, so nothing stays stuck in the app.
#[derive(Debug, Default)]
pub struct HeldInput {
    keys: HashSet<PhysicalKey>,
    buttons: HashSet<MouseButton>,
}

impl HeldInput {
    /// Whether `input` should be sent on; updates what is held.
    pub fn admit(&mut self, input: PersonInput) -> bool {
        match input {
            PersonInput::Key { key, pressed } => change(&mut self.keys, key, pressed),
            PersonInput::Button { button, pressed } => change(&mut self.buttons, button, pressed),
            PersonInput::Move { .. } | PersonInput::Wheel { .. } => true,
        }
    }

    /// Releases for everything held (keys first), and forgets it.
    pub fn release_all(&mut self) -> Vec<PersonInput> {
        let keys = self.keys.drain().map(|key| PersonInput::Key {
            key,
            pressed: false,
        });
        let buttons = self.buttons.drain().map(|button| PersonInput::Button {
            button,
            pressed: false,
        });
        keys.chain(buttons).collect()
    }
}

/// Adds or removes `item`; true if that changed the set.
fn change<T: std::hash::Hash + Eq>(held: &mut HashSet<T>, item: T, pressed: bool) -> bool {
    if pressed {
        held.insert(item)
    } else {
        held.remove(&item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(evdev: u16, pressed: bool) -> PersonInput {
        PersonInput::Key {
            key: PhysicalKey::new(evdev).unwrap(),
            pressed,
        }
    }

    fn button(pressed: bool) -> PersonInput {
        PersonInput::Button {
            button: MouseButton::Left,
            pressed,
        }
    }

    #[test]
    fn repeats_and_stray_releases_are_dropped() {
        let mut held = HeldInput::default();
        assert!(!held.admit(key(30, false)));
        assert!(held.admit(key(30, true)));
        assert!(!held.admit(key(30, true)));
        assert!(held.admit(key(30, false)));
        assert!(!held.admit(button(false)));
        assert!(held.admit(button(true)));
        assert!(!held.admit(button(true)));
    }

    #[test]
    fn release_all_lists_what_is_held_once() {
        let mut held = HeldInput::default();
        held.admit(key(29, true));
        held.admit(key(30, true));
        held.admit(key(30, false));
        held.admit(button(true));

        let released = held.release_all();

        assert_eq!(released, [key(29, false), button(false)]);
        assert!(held.release_all().is_empty());
    }
}

use std::collections::HashMap;

use smithay::input::keyboard::{Keycode, Keysym, XkbConfig, xkb};

use super::key_position::KeyPosition;
use crate::error::KeymapError;

/// Maps keysyms to the key (and Shift level) that produces them on the agent keyboard.
#[derive(Debug)]
pub struct KeyLookup {
    keys: HashMap<Keysym, KeyPosition>,
    /// The layout as an xkb keymap, for restoring it after a generated keymap.
    keymap_text: String,
    /// Keycodes the layout leaves without symbols. Generated keymaps put characters only
    /// here: some toolkits act on the raw keycode too, so reusing a real key's code (say,
    /// Backspace's) for another character would trigger that key.
    spare_keycodes: Vec<Keycode>,
}

impl KeyLookup {
    /// Builds the lookup from the same layout the agent keyboard uses.
    pub fn new(config: &XkbConfig<'_>) -> Result<Self, KeymapError> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            config.rules,
            config.model,
            config.layout,
            config.variant,
            config.options.clone(),
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .ok_or_else(|| KeymapError {
            layout: config.layout.to_owned(),
        })?;
        Ok(Self {
            keys: collect_keys(&keymap),
            spare_keycodes: spare_keycodes(&keymap),
            keymap_text: keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1),
        })
    }

    pub fn find(&self, keysym: Keysym) -> Option<KeyPosition> {
        self.keys.get(&keysym).copied()
    }

    pub fn keymap_text(&self) -> &str {
        &self.keymap_text
    }

    pub fn spare_keycodes(&self) -> &[Keycode] {
        &self.spare_keycodes
    }
}

/// Level 0 is the plain key and level 1 is Shift on every layout we use. When a keysym is
/// reachable from several keys, the lowest keycode without Shift wins.
fn collect_keys(keymap: &xkb::Keymap) -> HashMap<Keysym, KeyPosition> {
    let codes = keymap.min_keycode().raw()..=keymap.max_keycode().raw();
    let mut keys = HashMap::new();
    for level in 0..2 {
        for code in codes.clone().map(Keycode::new) {
            let shift = level == 1;
            for &keysym in keymap.key_get_syms_by_level(code, 0, level) {
                keys.entry(keysym).or_insert(KeyPosition { code, shift });
            }
        }
    }
    keys
}

/// Keycodes in xkb's usable range (9..=255) that have no symbol on any level.
fn spare_keycodes(keymap: &xkb::Keymap) -> Vec<Keycode> {
    (9..=255)
        .map(Keycode::new)
        .filter(|&code| {
            let levels = keymap.num_levels_for_key(code, 0);
            (0..levels).all(|level| keymap.key_get_syms_by_level(code, 0, level).is_empty())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::xkb_config;

    #[test]
    fn spare_keycodes_are_unused_and_plentiful() {
        let lookup = KeyLookup::new(&xkb_config()).unwrap();
        let spare = lookup.spare_keycodes();
        let backspace = lookup.find(Keysym::BackSpace).unwrap().code;
        assert!(!spare.contains(&backspace));
        assert!(spare.len() >= 8, "only {} spare keycodes", spare.len());
    }
}

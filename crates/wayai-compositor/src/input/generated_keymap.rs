//! Keymaps generated on the fly for typing characters the US layout lacks: every keysym the
//! text needs gets its own key, reachable without modifiers.

use std::fmt::Write;

use smithay::input::keyboard::{Keycode, Keysym, xkb};

/// xkb keycodes run from 8 to 255; 8 itself is not a usable key.
const FIRST_KEYCODE: u32 = 9;
const LAST_KEYCODE: u32 = 255;

/// The most distinct keysyms one generated keymap can hold.
pub const MAX_KEYS: usize = (LAST_KEYCODE - FIRST_KEYCODE + 1) as usize;

/// An xkb keymap (text v1 format) with `keysyms[i]` on [`keycode(i)`].
pub fn keymap_text(keysyms: &[Keysym]) -> String {
    let mut keycodes = String::new();
    let mut symbols = String::new();
    for (index, &keysym) in keysyms.iter().enumerate() {
        let name = xkb::keysym_get_name(keysym);
        let code = keycode(index).raw();
        let _ = writeln!(keycodes, "    <K{index}> = {code};");
        let _ = writeln!(symbols, "    key <K{index}> {{ [ {name} ] }};");
    }
    format!(
        "xkb_keymap {{\n\
         xkb_keycodes \"wayai\" {{\n    minimum = 8;\n    maximum = {LAST_KEYCODE};\n{keycodes}}};\n\
         xkb_types \"wayai\" {{ include \"complete\" }};\n\
         xkb_compatibility \"wayai\" {{ include \"complete\" }};\n\
         xkb_symbols \"wayai\" {{\n{symbols}}};\n\
         }};\n"
    )
}

/// The key that carries the `index`th keysym. `index` must be below [`MAX_KEYS`].
pub fn keycode(index: usize) -> Keycode {
    let offset = u32::try_from(index).expect("callers keep index below MAX_KEYS");
    Keycode::new(FIRST_KEYCODE + offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_and_maps_each_keysym_to_its_key() {
        let keysyms = [
            xkb::utf32_to_keysym('é'.into()),
            xkb::utf32_to_keysym('😀'.into()),
        ];
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_string(
            &context,
            keymap_text(&keysyms),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("generated keymap compiles");
        for (index, keysym) in keysyms.iter().enumerate() {
            let syms = keymap.key_get_syms_by_level(keycode(index), 0, 0);
            assert_eq!(syms, [*keysym]);
        }
    }

    #[test]
    fn max_keys_fit_in_the_keycode_range() {
        assert_eq!(keycode(MAX_KEYS - 1).raw(), LAST_KEYCODE);
    }
}

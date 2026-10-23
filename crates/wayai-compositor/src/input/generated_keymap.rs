//! Keymaps generated on the fly for typing characters the US layout lacks: each keysym the
//! text needs is put on one of the layout's spare keycodes, reachable without modifiers.

use std::fmt::Write;

use smithay::input::keyboard::{Keycode, Keysym, xkb};

/// An xkb keymap (text v1 format) with `keysyms[i]` on `keycodes[i]`. Both slices must have
/// the same length.
pub fn keymap_text(keysyms: &[Keysym], keycodes: &[Keycode]) -> String {
    let mut codes = String::new();
    let mut symbols = String::new();
    for (&keysym, &code) in keysyms.iter().zip(keycodes) {
        let name = xkb::keysym_get_name(keysym);
        let code = code.raw();
        let _ = writeln!(codes, "    <K{code}> = {code};");
        let _ = writeln!(symbols, "    key <K{code}> {{ [ {name} ] }};");
    }
    format!(
        "xkb_keymap {{\n\
         xkb_keycodes \"wayai\" {{\n    minimum = 8;\n    maximum = 255;\n{codes}}};\n\
         xkb_types \"wayai\" {{ include \"complete\" }};\n\
         xkb_compatibility \"wayai\" {{ include \"complete\" }};\n\
         xkb_symbols \"wayai\" {{\n{symbols}}};\n\
         }};\n"
    )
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
        let keycodes = [Keycode::new(97), Keycode::new(200)];
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_string(
            &context,
            keymap_text(&keysyms, &keycodes),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("generated keymap compiles");
        for (keysym, code) in keysyms.iter().zip(keycodes) {
            assert_eq!(keymap.key_get_syms_by_level(code, 0, 0), [*keysym]);
        }
    }
}

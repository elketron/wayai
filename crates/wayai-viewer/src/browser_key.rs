//! Browser `KeyboardEvent.code` values (the physical key, whatever the layout) as Linux
//! input event codes, which the compositor's US keyboard turns into keysyms.

use wayai_core::PhysicalKey;

/// `(code, KEY_* value)` for the keys of a PC keyboard.
const KEYS: &[(&str, u16)] = &[
    ("Escape", 1),
    ("Digit1", 2),
    ("Digit2", 3),
    ("Digit3", 4),
    ("Digit4", 5),
    ("Digit5", 6),
    ("Digit6", 7),
    ("Digit7", 8),
    ("Digit8", 9),
    ("Digit9", 10),
    ("Digit0", 11),
    ("Minus", 12),
    ("Equal", 13),
    ("Backspace", 14),
    ("Tab", 15),
    ("KeyQ", 16),
    ("KeyW", 17),
    ("KeyE", 18),
    ("KeyR", 19),
    ("KeyT", 20),
    ("KeyY", 21),
    ("KeyU", 22),
    ("KeyI", 23),
    ("KeyO", 24),
    ("KeyP", 25),
    ("BracketLeft", 26),
    ("BracketRight", 27),
    ("Enter", 28),
    ("ControlLeft", 29),
    ("KeyA", 30),
    ("KeyS", 31),
    ("KeyD", 32),
    ("KeyF", 33),
    ("KeyG", 34),
    ("KeyH", 35),
    ("KeyJ", 36),
    ("KeyK", 37),
    ("KeyL", 38),
    ("Semicolon", 39),
    ("Quote", 40),
    ("Backquote", 41),
    ("ShiftLeft", 42),
    ("Backslash", 43),
    ("KeyZ", 44),
    ("KeyX", 45),
    ("KeyC", 46),
    ("KeyV", 47),
    ("KeyB", 48),
    ("KeyN", 49),
    ("KeyM", 50),
    ("Comma", 51),
    ("Period", 52),
    ("Slash", 53),
    ("ShiftRight", 54),
    ("NumpadMultiply", 55),
    ("AltLeft", 56),
    ("Space", 57),
    ("CapsLock", 58),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("NumLock", 69),
    ("ScrollLock", 70),
    ("Numpad7", 71),
    ("Numpad8", 72),
    ("Numpad9", 73),
    ("NumpadSubtract", 74),
    ("Numpad4", 75),
    ("Numpad5", 76),
    ("Numpad6", 77),
    ("NumpadAdd", 78),
    ("Numpad1", 79),
    ("Numpad2", 80),
    ("Numpad3", 81),
    ("Numpad0", 82),
    ("NumpadDecimal", 83),
    ("IntlBackslash", 86),
    ("F11", 87),
    ("F12", 88),
    ("NumpadEnter", 96),
    ("ControlRight", 97),
    ("NumpadDivide", 98),
    ("PrintScreen", 99),
    ("AltRight", 100),
    ("Home", 102),
    ("ArrowUp", 103),
    ("PageUp", 104),
    ("ArrowLeft", 105),
    ("ArrowRight", 106),
    ("End", 107),
    ("ArrowDown", 108),
    ("PageDown", 109),
    ("Insert", 110),
    ("Delete", 111),
    ("Pause", 119),
    ("MetaLeft", 125),
    ("MetaRight", 126),
    ("ContextMenu", 127),
];

/// The key a browser `code` names, or `None` for codes this does not know (media keys,
/// IME keys): those are not sent to the app.
pub fn physical_key(code: &str) -> Option<PhysicalKey> {
    let (_, evdev) = KEYS.iter().find(|(name, _)| *name == code)?;
    PhysicalKey::new(*evdev).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evdev(code: &str) -> Option<u16> {
        physical_key(code).map(PhysicalKey::evdev)
    }

    #[test]
    fn letters_and_digits_sit_on_their_us_keys() {
        assert_eq!(evdev("KeyA"), Some(30));
        assert_eq!(evdev("KeyQ"), Some(16));
        assert_eq!(evdev("KeyZ"), Some(44));
        assert_eq!(evdev("Digit1"), Some(2));
        assert_eq!(evdev("Digit0"), Some(11));
    }

    #[test]
    fn modifiers_arrows_and_function_keys() {
        assert_eq!(evdev("ControlLeft"), Some(29));
        assert_eq!(evdev("ShiftLeft"), Some(42));
        assert_eq!(evdev("ShiftRight"), Some(54));
        assert_eq!(evdev("AltLeft"), Some(56));
        assert_eq!(evdev("MetaLeft"), Some(125));
        assert_eq!(evdev("ArrowUp"), Some(103));
        assert_eq!(evdev("ArrowLeft"), Some(105));
        assert_eq!(evdev("ArrowRight"), Some(106));
        assert_eq!(evdev("ArrowDown"), Some(108));
        assert_eq!(evdev("F1"), Some(59));
        assert_eq!(evdev("F10"), Some(68));
        assert_eq!(evdev("F11"), Some(87));
        assert_eq!(evdev("F12"), Some(88));
    }

    #[test]
    fn editing_and_whitespace_keys() {
        assert_eq!(evdev("Escape"), Some(1));
        assert_eq!(evdev("Tab"), Some(15));
        assert_eq!(evdev("Enter"), Some(28));
        assert_eq!(evdev("Backspace"), Some(14));
        assert_eq!(evdev("Space"), Some(57));
        assert_eq!(evdev("Delete"), Some(111));
    }

    #[test]
    fn unknown_codes_are_not_keys() {
        assert_eq!(evdev("MediaPlayPause"), None);
        assert_eq!(evdev("Unidentified"), None);
        assert_eq!(evdev(""), None);
        assert_eq!(evdev("keya"), None, "codes are case-sensitive");
    }

    #[test]
    fn no_code_or_key_appears_twice() {
        for (index, (name, evdev)) in KEYS.iter().enumerate() {
            let rest = &KEYS[index + 1..];
            assert!(rest.iter().all(|(other, _)| other != name), "{name}");
            assert!(rest.iter().all(|(_, other)| other != evdev), "{name}");
        }
    }
}

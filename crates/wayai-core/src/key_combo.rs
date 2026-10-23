use std::fmt;
use std::str::FromStr;

use crate::{KeyComboError, Modifier};

/// A key with optional modifiers, written like `ctrl+shift+t` or `Return`. The last part is
/// the key, as an xkb key name; whether that name exists is checked by the compositor.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    /// Sorted and deduplicated, so equal combos compare equal.
    modifiers: Vec<Modifier>,
    key: String,
}

impl KeyCombo {
    #[must_use]
    pub fn modifiers(&self) -> &[Modifier] {
        &self.modifiers
    }

    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl FromStr for KeyCombo {
    type Err = KeyComboError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        if s.is_empty() {
            return Err(KeyComboError::Empty);
        }
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        if parts.iter().any(|part| part.is_empty()) {
            return Err(KeyComboError::EmptyPart(s.to_owned()));
        }
        let key = parts.pop().ok_or(KeyComboError::Empty)?.to_owned();
        let mut modifiers = parts
            .into_iter()
            .map(parse_modifier)
            .collect::<Result<Vec<_>, _>>()?;
        modifiers.sort_unstable();
        modifiers.dedup();
        Ok(Self { modifiers, key })
    }
}

impl fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for modifier in &self.modifiers {
            let name = match modifier {
                Modifier::Ctrl => "ctrl",
                Modifier::Shift => "shift",
                Modifier::Alt => "alt",
                Modifier::Super => "super",
            };
            write!(f, "{name}+")?;
        }
        f.write_str(&self.key)
    }
}

fn parse_modifier(name: &str) -> Result<Modifier, KeyComboError> {
    match name.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Ok(Modifier::Ctrl),
        "shift" => Ok(Modifier::Shift),
        "alt" => Ok(Modifier::Alt),
        "super" | "meta" | "logo" | "win" | "cmd" => Ok(Modifier::Super),
        _ => Err(KeyComboError::UnknownModifier(name.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifiers_and_key() {
        let combo: KeyCombo = "Shift+ctrl+t".parse().unwrap();
        assert_eq!(combo.modifiers(), [Modifier::Ctrl, Modifier::Shift]);
        assert_eq!(combo.key(), "t");
    }

    #[test]
    fn bare_key_has_no_modifiers() {
        let combo: KeyCombo = "Return".parse().unwrap();
        assert!(combo.modifiers().is_empty());
        assert_eq!(combo.to_string(), "Return");
    }

    #[test]
    fn display_is_normalized() {
        let combo: KeyCombo = "shift + CTRL + ctrl + s".parse().unwrap();
        assert_eq!(combo.to_string(), "ctrl+shift+s");
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!("".parse::<KeyCombo>(), Err(KeyComboError::Empty));
        assert!(matches!(
            "ctrl+".parse::<KeyCombo>(),
            Err(KeyComboError::EmptyPart(_))
        ));
        assert!(matches!(
            "hyper+a".parse::<KeyCombo>(),
            Err(KeyComboError::UnknownModifier(_))
        ));
    }
}

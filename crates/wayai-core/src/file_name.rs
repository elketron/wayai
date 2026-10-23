//! Validation shared by names that become file or directory names (goldens, recordings):
//! they must not be able to leave their directory.

use crate::NameError;

/// The longest name allowed.
pub const MAX_LEN: usize = 64;

/// Checks `name` for a `kind` of thing ("golden", "recording"): 1 to [`MAX_LEN`] letters,
/// digits, `-`, `_` and `.`, not starting with `.`.
pub fn check(kind: &'static str, name: &str) -> Result<(), NameError> {
    if name.is_empty() || name.len() > MAX_LEN {
        return Err(NameError::Length {
            kind,
            name: name.to_owned(),
        });
    }
    if name.starts_with('.') {
        return Err(NameError::LeadingDot {
            kind,
            name: name.to_owned(),
        });
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if !name.chars().all(allowed) {
        return Err(NameError::Characters {
            kind,
            name: name.to_owned(),
        });
    }
    Ok(())
}

use std::fmt;
use std::str::FromStr;

use crate::GoldenNameError;

/// The name of a golden screenshot. Letters, digits, `-`, `_` and `.`, at most 64
/// characters, not starting with `.`: safe to use as a file name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GoldenName(String);

impl GoldenName {
    pub const MAX_LEN: usize = 64;

    /// # Errors
    /// Returns [`GoldenNameError`] for an empty or too long name, a leading `.`, or other
    /// characters.
    pub fn new(name: &str) -> Result<Self, GoldenNameError> {
        if name.is_empty() || name.len() > Self::MAX_LEN {
            return Err(GoldenNameError::Length(name.to_owned()));
        }
        if name.starts_with('.') {
            return Err(GoldenNameError::LeadingDot(name.to_owned()));
        }
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        if !name.chars().all(allowed) {
            return Err(GoldenNameError::Characters(name.to_owned()));
        }
        Ok(Self(name.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for GoldenName {
    type Err = GoldenNameError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::new(name)
    }
}

impl fmt::Display for GoldenName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_file_safe_names() {
        assert_eq!(
            GoldenName::new("login-page_v2.ok").unwrap().as_str(),
            "login-page_v2.ok"
        );
    }

    #[test]
    fn rejects_names_that_could_leave_the_directory() {
        assert!(GoldenName::new("../etc").is_err());
        assert!(GoldenName::new("a/b").is_err());
        assert!(GoldenName::new(".hidden").is_err());
        assert!(GoldenName::new("").is_err());
        assert!(GoldenName::new(&"x".repeat(65)).is_err());
    }
}

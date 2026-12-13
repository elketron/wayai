use std::fmt;
use std::str::FromStr;

use crate::{NameError, file_name};

/// Identifier for a wayai compositor session. Letters, digits, `-`, `_` and `.`, at most 64
/// characters, not starting with `.`: safe in URLs and logs.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(String);

impl SessionId {
    /// # Errors
    /// Returns [`NameError`] for an empty or too long name, a leading `.`, or other
    /// characters.
    pub fn new(name: &str) -> Result<Self, NameError> {
        file_name::check("session", name)?;
        Ok(Self(name.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for SessionId {
    type Err = NameError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::new(name)
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_url_safe_names() {
        assert_eq!(SessionId::new("android-1").unwrap().as_str(), "android-1");
        assert_eq!(SessionId::new("s-1").unwrap().as_str(), "s-1");
    }

    #[test]
    fn rejects_invalid_names() {
        assert!(SessionId::new("").is_err());
        assert!(SessionId::new(".hidden").is_err());
        assert!(SessionId::new("a/b").is_err());
        assert!(SessionId::new("a b").is_err());
        assert!(SessionId::new(&"x".repeat(65)).is_err());
    }
}

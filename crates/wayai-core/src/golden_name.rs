use std::fmt;
use std::str::FromStr;

use crate::{NameError, file_name};

/// The name of a golden screenshot. Letters, digits, `-`, `_` and `.`, at most 64
/// characters, not starting with `.`: safe to use as a file name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GoldenName(String);

impl GoldenName {
    /// # Errors
    /// Returns [`NameError`] for an empty or too long name, a leading `.`, or other
    /// characters.
    pub fn new(name: &str) -> Result<Self, NameError> {
        file_name::check("golden", name)?;
        Ok(Self(name.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for GoldenName {
    type Err = NameError;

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

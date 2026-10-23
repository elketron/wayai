use std::fmt;
use std::str::FromStr;

use crate::{NameError, file_name};

/// The name of a recording. Letters, digits, `-`, `_` and `.`, at most 64
/// characters, not starting with `.`: safe to use as a file name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RecordingName(String);

impl RecordingName {
    /// # Errors
    /// Returns [`NameError`] for an empty or too long name, a leading `.`, or other
    /// characters.
    pub fn new(name: &str) -> Result<Self, NameError> {
        file_name::check("recording", name)?;
        Ok(Self(name.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for RecordingName {
    type Err = NameError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::new(name)
    }
}

impl fmt::Display for RecordingName {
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
            RecordingName::new("session-1.v2").unwrap().as_str(),
            "session-1.v2"
        );
    }

    #[test]
    fn rejects_names_that_could_leave_the_directory() {
        assert!(RecordingName::new("../etc").is_err());
        assert!(RecordingName::new("a/b").is_err());
        assert!(RecordingName::new(".hidden").is_err());
        assert!(RecordingName::new("").is_err());
        assert!(RecordingName::new(&"x".repeat(65)).is_err());
    }
}

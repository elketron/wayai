use std::fmt::{self, Write};

use crate::error::TokenError;

/// Random bytes in a generated token.
const RANDOM_BYTES: usize = 32;
/// 32 bytes in unpadded base64url; shorter text cannot carry that much entropy.
const MIN_LENGTH: usize = 43;
const MAX_LENGTH: usize = 512;

/// A secret a client presents to be let in: hex or base64url text worth at least 32 random
/// bytes. Compared in constant time, and never shown by `Debug`.
#[derive(Clone)]
pub struct Token(String);

impl Token {
    /// A new token: 32 bytes from the system's random source, as 64 hex digits.
    ///
    /// # Errors
    /// If the system gives no random bytes.
    pub fn generate() -> Result<Self, TokenError> {
        let mut bytes = [0_u8; RANDOM_BYTES];
        getrandom::fill(&mut bytes).map_err(|err| TokenError::NoRandomness(err.to_string()))?;
        let mut hex = String::with_capacity(RANDOM_BYTES * 2);
        for byte in bytes {
            // Writing to a String cannot fail.
            let _ = write!(hex, "{byte:02x}");
        }
        Ok(Self(hex))
    }

    /// A token someone stored. Surrounding whitespace (a file's final newline) is ignored.
    ///
    /// # Errors
    /// If the text is too short to be a secret, too long, or not hex / base64url.
    pub fn parse(text: &str) -> Result<Self, TokenError> {
        let text = text.trim();
        let length = text.len();
        if length < MIN_LENGTH {
            return Err(TokenError::TooShort {
                length,
                minimum: MIN_LENGTH,
            });
        }
        if length > MAX_LENGTH {
            return Err(TokenError::TooLong {
                length,
                maximum: MAX_LENGTH,
            });
        }
        if !text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(TokenError::BadCharacter);
        }
        Ok(Self(text.to_owned()))
    }

    /// Whether `presented` is this token. Takes the same time wherever the first difference
    /// is, so a wrong guess does not learn how close it was.
    #[must_use]
    pub fn matches(&self, presented: &str) -> bool {
        let (ours, theirs) = (self.0.as_bytes(), presented.as_bytes());
        if ours.len() != theirs.len() {
            return false;
        }
        let difference = ours
            .iter()
            .zip(theirs)
            .fold(0_u8, |seen, (a, b)| seen | (a ^ b));
        std::hint::black_box(difference) == 0
    }

    /// The secret itself, for handing to its owner (a file, a URL they asked for). Never log
    /// it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<secret>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tokens_are_64_hex_digits_and_differ() {
        let first = Token::generate().unwrap();
        let second = Token::generate().unwrap();

        assert_eq!(first.expose().len(), 64);
        assert!(first.expose().bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!first.matches(second.expose()));
    }

    #[test]
    fn matches_only_the_exact_text() {
        let token = Token::generate().unwrap();
        let mut close = token.expose().to_owned();
        let last = if close.ends_with('0') { '1' } else { '0' };
        close.pop();
        close.push(last);

        assert!(token.matches(token.expose()));
        assert!(!token.matches(&close));
        assert!(!token.matches(&token.expose()[..63]));
        assert!(!token.matches(""));
    }

    #[test]
    fn parsing_takes_hex_and_base64url_of_32_bytes_and_refuses_the_rest() {
        let base64url = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMN-_0";
        assert_eq!(base64url.len(), 43);

        assert!(Token::parse(base64url).is_ok());
        assert!(Token::parse(&format!("{}\n", "a1".repeat(32))).is_ok());
        assert!(matches!(
            Token::parse("short"),
            Err(TokenError::TooShort { .. })
        ));
        assert!(matches!(
            Token::parse(&"a".repeat(513)),
            Err(TokenError::TooLong { .. })
        ));
        assert!(matches!(
            Token::parse(&"a b".repeat(20)),
            Err(TokenError::BadCharacter)
        ));
    }

    #[test]
    fn debug_does_not_show_the_secret() {
        let token = Token::generate().unwrap();

        assert!(!format!("{token:?}").contains(token.expose()));
    }
}

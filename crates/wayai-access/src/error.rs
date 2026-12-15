use std::path::PathBuf;

/// Why a string is not a usable token, or why none could be made.
#[derive(Debug, thiserror::Error)]
pub enum TokenError {
    #[error("the token is too short: {length} characters, at least {minimum} are needed")]
    TooShort { length: usize, minimum: usize },
    #[error("the token is too long: {length} characters, at most {maximum} are allowed")]
    TooLong { length: usize, maximum: usize },
    #[error("the token may only contain letters, digits, `-` and `_` (hex or base64url)")]
    BadCharacter,
    #[error("the system gave no random bytes: {0}")]
    NoRandomness(String),
}

/// Why the token file could not be used.
#[derive(Debug, thiserror::Error)]
pub enum TokenFileError {
    #[error(
        "token file {path} can be used by other users (mode {mode:03o}); \
         run `chmod 600 {path}` and start wayai again"
    )]
    TooOpen { path: PathBuf, mode: u32 },
    #[error("token file {path} is not a regular file; remove it or pass another --token-file")]
    NotAFile { path: PathBuf },
    #[error(
        "token file {path} does not hold a usable token ({source}); \
         delete it and start wayai again to get a new one"
    )]
    Invalid { path: PathBuf, source: TokenError },
    #[error("token file {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Token(#[from] TokenError),
}

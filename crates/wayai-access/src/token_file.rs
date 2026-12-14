use std::fs::{self, DirBuilder, Metadata, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::error::TokenFileError;
use crate::token::Token;

/// Permission bits that let anyone but the owner in.
const GROUP_AND_OTHERS: u32 = 0o077;

/// The file that keeps the token between runs, readable by its owner only.
#[derive(Debug, Clone)]
pub struct TokenFile {
    path: PathBuf,
}

impl TokenFile {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The stored token, or a new one written to the file (mode 0600, in a directory made
    /// with mode 0700 if it did not exist).
    ///
    /// # Errors
    /// If the file exists but its group or others have any access to it, if it holds no
    /// usable token, or if it cannot be read or written.
    pub fn load_or_create(&self) -> Result<Token, TokenFileError> {
        match fs::metadata(&self.path) {
            Ok(metadata) => self.load(&metadata),
            Err(err) if err.kind() == ErrorKind::NotFound => self.create(),
            Err(source) => Err(self.io(source)),
        }
    }

    fn load(&self, metadata: &Metadata) -> Result<Token, TokenFileError> {
        let path = self.path.clone();
        if !metadata.is_file() {
            return Err(TokenFileError::NotAFile { path });
        }
        let mode = metadata.permissions().mode() & 0o777;
        if mode & GROUP_AND_OTHERS != 0 {
            return Err(TokenFileError::TooOpen { path, mode });
        }
        let text = fs::read_to_string(&self.path).map_err(|source| self.io(source))?;
        Token::parse(&text).map_err(|source| TokenFileError::Invalid { path, source })
    }

    fn create(&self) -> Result<Token, TokenFileError> {
        if let Some(parent) = self.path.parent().filter(|parent| !parent.exists()) {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)
                .map_err(|source| self.io(source))?;
        }
        let token = Token::generate()?;
        let created = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.path);
        let mut file = match created {
            Ok(file) => file,
            // Another wayai made it in the meantime: use that one.
            Err(err) if err.kind() == ErrorKind::AlreadyExists => return self.reload(),
            Err(source) => return Err(self.io(source)),
        };
        writeln!(file, "{}", token.expose()).map_err(|source| self.io(source))?;
        Ok(token)
    }

    fn reload(&self) -> Result<Token, TokenFileError> {
        let metadata = fs::metadata(&self.path).map_err(|source| self.io(source))?;
        self.load(&metadata)
    }

    fn io(&self, source: std::io::Error) -> TokenFileError {
        TokenFileError::Io {
            path: self.path.clone(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A fresh directory that does not exist yet.
    fn scratch() -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "wayai-token-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_missing_file_is_created_owner_only_in_an_owner_only_directory() {
        let dir = scratch();
        let file = TokenFile::new(dir.join("wayai").join("token"));

        let token = file.load_or_create().unwrap();

        assert_eq!(mode(file.path()), 0o600);
        assert_eq!(mode(&dir.join("wayai")), 0o700);
        let stored = fs::read_to_string(file.path()).unwrap();
        assert_eq!(stored.trim_end(), token.expose());
        assert_eq!(token.expose().len(), 64, "32 random bytes as hex");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_existing_directory_keeps_its_mode() {
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, Permissions::from_mode(0o755)).unwrap();

        TokenFile::new(dir.join("token")).load_or_create().unwrap();

        assert_eq!(mode(&dir), 0o755);
        assert_eq!(mode(&dir.join("token")), 0o600);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_token_is_reused_on_later_starts() {
        let dir = scratch();
        let file = TokenFile::new(dir.join("token"));

        let first = file.load_or_create().unwrap();
        let second = file.load_or_create().unwrap();

        assert_eq!(first.expose(), second.expose());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_others_can_read_is_refused_with_the_fix() {
        for open in [0o640, 0o604, 0o660, 0o644, 0o610] {
            let dir = scratch();
            let file = TokenFile::new(dir.join("token"));
            let before = file.load_or_create().unwrap();
            fs::set_permissions(file.path(), Permissions::from_mode(open)).unwrap();

            let err = file.load_or_create().unwrap_err();

            assert!(
                matches!(err, TokenFileError::TooOpen { mode, .. } if mode == open),
                "{open:o}: {err}"
            );
            let message = err.to_string();
            assert!(message.contains("chmod 600"), "{message}");
            assert!(!message.contains(before.expose()), "{message}");
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn owner_only_modes_are_accepted() {
        for closed in [0o600, 0o400] {
            let dir = scratch();
            let file = TokenFile::new(dir.join("token"));
            file.load_or_create().unwrap();
            fs::set_permissions(file.path(), Permissions::from_mode(closed)).unwrap();

            assert!(file.load_or_create().is_ok(), "{closed:o}");
            fs::set_permissions(file.path(), Permissions::from_mode(0o600)).unwrap();
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_file_without_a_usable_token_is_refused_and_left_alone() {
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        let file = TokenFile::new(dir.join("token"));
        fs::write(file.path(), "hunter2\n").unwrap();
        fs::set_permissions(file.path(), Permissions::from_mode(0o600)).unwrap();

        let err = file.load_or_create().unwrap_err();

        assert!(matches!(err, TokenFileError::Invalid { .. }), "{err}");
        assert!(!err.to_string().contains("hunter2"), "{err}");
        assert_eq!(fs::read_to_string(file.path()).unwrap(), "hunter2\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_directory_in_the_files_place_is_refused() {
        let dir = scratch();
        fs::create_dir_all(dir.join("token")).unwrap();
        fs::set_permissions(dir.join("token"), Permissions::from_mode(0o700)).unwrap();

        let err = TokenFile::new(dir.join("token"))
            .load_or_create()
            .unwrap_err();

        assert!(matches!(err, TokenFileError::NotAFile { .. }), "{err}");
        fs::remove_dir_all(dir).unwrap();
    }
}

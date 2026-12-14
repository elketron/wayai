use std::path::{Path, PathBuf};

use axum::http::{HeaderMap, header};

use crate::error::TokenError;
use crate::session_cookie::SessionCookie;
use crate::token::Token;

/// What lets a request in: the token, and the session cookie browsers get for it.
#[derive(Debug)]
pub struct Credentials {
    token: Token,
    session: SessionCookie,
    /// Where the token is kept, to tell refused clients where to look.
    token_file: PathBuf,
}

impl Credentials {
    /// # Errors
    /// If the system gives no random bytes for the session value.
    pub fn new(token: Token, token_file: PathBuf) -> Result<Self, TokenError> {
        Ok(Self {
            token,
            session: SessionCookie::generate()?,
            token_file,
        })
    }

    pub fn token_file(&self) -> &Path {
        &self.token_file
    }

    pub fn session(&self) -> &SessionCookie {
        &self.session
    }

    /// Whether `presented` is the token.
    pub fn accepts(&self, presented: &str) -> bool {
        self.token.matches(presented)
    }

    /// Whether the request carries `Authorization: Bearer <token>`.
    pub fn has_bearer(&self, headers: &HeaderMap) -> bool {
        headers
            .get_all(header::AUTHORIZATION)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .filter_map(bearer)
            .any(|presented| self.token.matches(presented))
    }

    /// Whether the request carries the session cookie.
    pub fn has_session(&self, headers: &HeaderMap) -> bool {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .any(|cookies| self.session.is_in(cookies))
    }
}

/// The token of a `Bearer <token>` authorization value; the scheme's case does not matter.
fn bearer(authorization: &str) -> Option<&str> {
    let (scheme, token) = authorization.trim().split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credentials() -> (Credentials, String) {
        let token = Token::generate().unwrap();
        let text = token.expose().to_owned();
        (
            Credentials::new(token, PathBuf::from("/nowhere")).unwrap(),
            text,
        )
    }

    fn with(name: header::HeaderName, value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(name, value.parse().unwrap());
        headers
    }

    #[test]
    fn the_bearer_header_must_carry_the_token() {
        let (credentials, token) = credentials();
        let auth = |value: String| with(header::AUTHORIZATION, &value);

        assert!(credentials.has_bearer(&auth(format!("Bearer {token}"))));
        assert!(credentials.has_bearer(&auth(format!("bearer {token}"))));
        assert!(!credentials.has_bearer(&auth(format!("Bearer {token}x"))));
        assert!(!credentials.has_bearer(&auth(format!("Basic {token}"))));
        assert!(!credentials.has_bearer(&auth(token.clone())));
        assert!(!credentials.has_bearer(&auth("Bearer".to_owned())));
        assert!(!credentials.has_bearer(&HeaderMap::new()));
    }

    #[test]
    fn the_session_is_not_the_token_and_each_only_works_in_its_place() {
        let (credentials, token) = credentials();
        let set = credentials.session().set_cookie();
        let pair = set.split(';').next().unwrap();
        let session = pair.split_once('=').unwrap().1;

        assert_ne!(session, token);
        assert!(credentials.has_session(&with(header::COOKIE, pair)));
        assert!(!credentials.has_session(&with(header::COOKIE, &format!("wayai_token={token}"))));
        assert!(
            !credentials.has_bearer(&with(header::AUTHORIZATION, &format!("Bearer {session}")))
        );
        assert!(!credentials.accepts(session));
        assert!(credentials.accepts(&token));
    }
}

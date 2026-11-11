use std::path::PathBuf;
use std::sync::Arc;

use axum::{Router, middleware};

use crate::credentials::Credentials;
use crate::error::TokenError;
use crate::guard;
use crate::token::Token;

/// The rule for who may use the HTTP listener. Every request must be same-origin; with a
/// token, it must also present that token or the session cookie given for it.
#[derive(Debug, Clone)]
pub struct Access {
    credentials: Option<Arc<Credentials>>,
}

impl Access {
    /// No token is needed (`--no-auth`); the same-origin rule still holds.
    #[must_use]
    pub fn open() -> Self {
        Self { credentials: None }
    }

    /// Requests must present `token`. `token_file` is where it is kept; refusals name that
    /// path (never the token) so the owner knows where to look.
    ///
    /// # Errors
    /// If the system gives no random bytes for the browser session value.
    pub fn with_token(token: Token, token_file: impl Into<PathBuf>) -> Result<Self, TokenError> {
        let credentials = Credentials::new(token, token_file.into())?;
        Ok(Self {
            credentials: Some(Arc::new(credentials)),
        })
    }

    /// Puts the check in front of every route of `router`, its fallback included. Apply it
    /// last, to the whole application.
    pub fn protect(&self, router: Router) -> Router {
        router.layer(middleware::from_fn_with_state(self.clone(), guard::check))
    }

    pub(crate) fn credentials(&self) -> Option<&Credentials> {
        self.credentials.as_deref()
    }
}

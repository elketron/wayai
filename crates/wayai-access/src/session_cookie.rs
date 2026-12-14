use crate::error::TokenError;
use crate::token::Token;

/// What a browser holds after it opened the viewer with the token: a random value made when
/// wayai started and kept only in memory. It is not the token and says nothing about it, so
/// the long-lived secret never sits in a browser's cookie jar; it stops working when wayai
/// exits.
#[derive(Debug, Clone)]
pub struct SessionCookie(Token);

impl SessionCookie {
    pub const NAME: &str = "wayai_token";

    /// A fresh session value.
    ///
    /// # Errors
    /// If the system gives no random bytes.
    pub fn generate() -> Result<Self, TokenError> {
        Token::generate().map(Self)
    }

    /// The `Set-Cookie` value that hands the session to the browser: not readable by
    /// scripts, sent only with same-site requests, only under `/view`. No `Secure`, because
    /// wayai speaks plain HTTP.
    #[must_use]
    pub fn set_cookie(&self) -> String {
        format!(
            "{}={}; HttpOnly; SameSite=Strict; Path=/view",
            Self::NAME,
            self.0.expose()
        )
    }

    /// Whether a `Cookie` header carries this session.
    #[must_use]
    pub fn is_in(&self, cookie_header: &str) -> bool {
        cookie_header
            .split(';')
            .filter_map(|pair| pair.trim().split_once('='))
            .any(|(name, value)| name == Self::NAME && self.0.matches(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value_of(session: &SessionCookie) -> String {
        let set = session.set_cookie();
        let pair = set.split(';').next().unwrap();
        pair.split_once('=').unwrap().1.to_owned()
    }

    #[test]
    fn the_cookie_has_exactly_the_agreed_attributes() {
        let session = SessionCookie::generate().unwrap();
        let set = session.set_cookie();
        let attributes: Vec<&str> = set.split("; ").skip(1).collect();

        assert!(set.starts_with("wayai_token="));
        assert_eq!(attributes, ["HttpOnly", "SameSite=Strict", "Path=/view"]);
    }

    #[test]
    fn is_found_among_other_cookies_and_only_with_the_right_value() {
        let session = SessionCookie::generate().unwrap();
        let other = SessionCookie::generate().unwrap();
        let value = value_of(&session);

        assert!(session.is_in(&format!("wayai_token={value}")));
        assert!(session.is_in(&format!("theme=dark; wayai_token={value}; x=1")));
        assert!(!session.is_in(&format!("wayai_token={}", value_of(&other))));
        assert!(!session.is_in(&format!("other={value}")));
        assert!(!session.is_in("wayai_token="));
        assert!(!session.is_in(""));
    }
}

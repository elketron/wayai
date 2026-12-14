//! Who may talk to wayai's HTTP listener. One layer ([`Access::protect`]) sits in front of
//! both the MCP endpoint and the viewer and decides for every request, before any handler
//! runs:
//!
//! 1. **Same origin.** A request that carries an `Origin` header (every browser WebSocket
//!    and cross-origin request does) is refused with 403 unless that origin is the one the
//!    request was addressed to: `http://` plus its `Host` header. So a page on another site,
//!    or on another local port, cannot use wayai through the person's browser. Requests
//!    without `Origin` (other programs, plain navigations) pass this rule.
//! 2. **The token.** Unless access is [`Access::open`], a request must present the shared
//!    secret from the token file as `Authorization: Bearer <token>`, or, under `/view`
//!    only, the session cookie a browser gets by opening a page there with `?token=<token>`. Anything else
//!    is refused with 401. The cookie holds a random value made at startup, never the token.
//!
//! Handlers never check either again.

mod access;
mod credentials;
mod error;
mod guard;
mod origin;
mod query;
mod refusal;
mod session_cookie;
mod token;
mod token_file;

pub use access::Access;
pub use error::{TokenError, TokenFileError};
pub use session_cookie::SessionCookie;
pub use token::Token;
pub use token_file::TokenFile;

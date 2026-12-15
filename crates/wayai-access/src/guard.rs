//! The one place that decides whether a request may reach a handler.

use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::access::Access;
use crate::credentials::Credentials;
use crate::{origin, query, refusal};

/// What happens to a request.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    /// It goes on to its handler.
    Pass,
    /// Its `Origin` is not the origin it was addressed to: 403.
    CrossOrigin,
    /// A browser opened a viewer page with the token: it gets the session cookie and is sent
    /// to this location, the same page without the token.
    SignIn(String),
    /// It presented nothing valid: 401.
    Unauthorized,
}

pub async fn check(State(access): State<Access>, request: Request, next: Next) -> Response {
    let verdict = verdict(&access, &request);
    // Only a request judged against credentials can be asked for them; without any, refuse.
    match (verdict, access.credentials()) {
        (Verdict::Pass, _) => next.run(request).await,
        (Verdict::CrossOrigin, _) => refusal::cross_origin(),
        (Verdict::SignIn(location), Some(credentials)) => {
            refusal::sign_in(&location, credentials.session())
        }
        (Verdict::Unauthorized, Some(credentials)) => {
            refusal::unauthorized(&request, credentials.token_file())
        }
        (Verdict::SignIn(_) | Verdict::Unauthorized, None) => {
            StatusCode::UNAUTHORIZED.into_response()
        }
    }
}

fn verdict(access: &Access, request: &Request) -> Verdict {
    if !origin::allows(request.headers()) {
        return Verdict::CrossOrigin;
    }
    let Some(credentials) = access.credentials() else {
        return Verdict::Pass;
    };
    if credentials.has_bearer(request.headers()) {
        return Verdict::Pass;
    }
    if let Some(presented) = url_token(request) {
        return sign_in(credentials, request, presented);
    }
    // The cookie is the viewer's alone, as its `Path` says; MCP takes only the bearer.
    let in_viewer = refusal::is_viewer_path(request.uri().path());
    if in_viewer && credentials.has_session(request.headers()) {
        return Verdict::Pass;
    }
    Verdict::Unauthorized
}

/// The token in the URL of a page request under `/view`, the only place one is read.
fn url_token(request: &Request) -> Option<&str> {
    if request.method() != Method::GET || !refusal::is_viewer_path(request.uri().path()) {
        return None;
    }
    request.uri().query().and_then(query::token)
}

fn sign_in(credentials: &Credentials, request: &Request, presented: &str) -> Verdict {
    if !credentials.accepts(presented) {
        return Verdict::Unauthorized;
    }
    let uri = request.uri();
    Verdict::SignIn(query::same_page_without_token(
        uri.path(),
        uri.query().unwrap_or_default(),
    ))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::header;

    use super::*;
    use crate::token::Token;

    const HOST: &str = "127.0.0.1:7878";

    fn request(method: Method, uri: &str, headers: &[(header::HeaderName, String)]) -> Request {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, HOST);
        for (name, value) in headers {
            builder = builder.header(name, value);
        }
        builder.body(Body::empty()).unwrap()
    }

    fn get(uri: &str, headers: &[(header::HeaderName, String)]) -> Request {
        request(Method::GET, uri, headers)
    }

    fn protected() -> (Access, String) {
        let token = Token::generate().unwrap();
        let text = token.expose().to_owned();
        (Access::with_token(token, "/nowhere").unwrap(), text)
    }

    fn cookie(access: &Access) -> (header::HeaderName, String) {
        let set = access.credentials().unwrap().session().set_cookie();
        (header::COOKIE, set.split(';').next().unwrap().to_owned())
    }

    #[test]
    fn nothing_presented_is_unauthorized_everywhere() {
        let (access, _) = protected();

        for uri in ["/mcp", "/view", "/view/ws", "/view/annotations", "/", "/x"] {
            assert_eq!(verdict(&access, &get(uri, &[])), Verdict::Unauthorized);
        }
    }

    #[test]
    fn the_bearer_passes_everywhere_and_never_signs_in() {
        let (access, token) = protected();
        let bearer = [(header::AUTHORIZATION, format!("Bearer {token}"))];

        for uri in ["/mcp", "/view", "/view/ws", "/view?bare=1"] {
            assert_eq!(verdict(&access, &get(uri, &bearer)), Verdict::Pass);
        }
        let with_both = get(&format!("/view?token={token}"), &bearer);
        assert_eq!(verdict(&access, &with_both), Verdict::Pass);
    }

    #[test]
    fn the_url_token_signs_a_browser_in_on_viewer_pages_only() {
        let (access, token) = protected();
        let view = get(&format!("/view?bare=1&token={token}&drive=0"), &[]);
        let recordings = get(&format!("/view/recordings?token={token}"), &[]);
        let mcp = get(&format!("/mcp?token={token}"), &[]);
        let lookalike = get(&format!("/viewer?token={token}"), &[]);
        let post = request(
            Method::POST,
            &format!("/view/annotations?token={token}"),
            &[],
        );

        assert_eq!(
            verdict(&access, &view),
            Verdict::SignIn("view?bare=1&drive=0".to_owned())
        );
        assert_eq!(
            verdict(&access, &recordings),
            Verdict::SignIn("recordings".to_owned())
        );
        assert_eq!(verdict(&access, &mcp), Verdict::Unauthorized);
        assert_eq!(verdict(&access, &lookalike), Verdict::Unauthorized);
        assert_eq!(verdict(&access, &post), Verdict::Unauthorized);
    }

    #[test]
    fn a_wrong_url_token_is_unauthorized_even_with_a_session() {
        let (access, token) = protected();
        let wrong = format!("/view?token={}", token.replace(|_| true, "0"));

        assert_eq!(verdict(&access, &get(&wrong, &[])), Verdict::Unauthorized);
        assert_eq!(
            verdict(&access, &get(&wrong, &[cookie(&access)])),
            Verdict::Unauthorized
        );
        assert_eq!(
            verdict(&access, &get("/view?token=", &[])),
            Verdict::Unauthorized
        );
    }

    #[test]
    fn the_session_cookie_passes_and_another_instances_does_not() {
        let (access, _) = protected();
        let (other, _) = protected();

        assert_eq!(
            verdict(&access, &get("/view/ws", &[cookie(&access)])),
            Verdict::Pass
        );
        assert_eq!(
            verdict(&access, &get("/view/ws", &[cookie(&other)])),
            Verdict::Unauthorized
        );
        assert_eq!(
            verdict(&access, &get("/mcp", &[cookie(&access)])),
            Verdict::Unauthorized,
            "the cookie is for the viewer only"
        );
    }

    #[test]
    fn a_foreign_origin_is_refused_whatever_else_is_presented() {
        let (access, token) = protected();
        let foreign = (header::ORIGIN, "http://127.0.0.1:3000".to_owned());
        let own = (header::ORIGIN, format!("http://{HOST}"));
        let bearer = (header::AUTHORIZATION, format!("Bearer {token}"));

        for access in [&access, &Access::open()] {
            let refused = get("/view/ws", &[foreign.clone(), bearer.clone()]);
            let allowed = get("/view/ws", &[own.clone(), bearer.clone()]);
            assert_eq!(verdict(access, &refused), Verdict::CrossOrigin);
            assert_eq!(verdict(access, &allowed), Verdict::Pass);
        }
        let signing_in = get(&format!("/view?token={token}"), &[foreign]);
        assert_eq!(verdict(&access, &signing_in), Verdict::CrossOrigin);
    }

    #[test]
    fn open_access_needs_nothing_but_the_same_origin() {
        let open = Access::open();

        assert_eq!(verdict(&open, &get("/mcp", &[])), Verdict::Pass);
        assert_eq!(verdict(&open, &get("/view?token=x", &[])), Verdict::Pass);
    }
}

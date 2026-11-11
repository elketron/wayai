//! The answers given instead of running a handler.

use std::path::Path;

use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

use crate::session_cookie::SessionCookie;

/// Whether `path` is the viewer page or below it.
pub fn is_viewer_path(path: &str) -> bool {
    path == "/view" || path.starts_with("/view/")
}

/// 403: the request came from a page of another origin.
pub fn cross_origin() -> Response {
    (
        StatusCode::FORBIDDEN,
        "wayai: cross-origin request refused: its Origin is not the address it was sent to.\n",
    )
        .into_response()
}

/// 303 to the same page without the token, with the session cookie. The answer is not
/// cached, and the page it leads to learns no referrer.
pub fn sign_in(location: &str, session: &SessionCookie) -> Response {
    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, location.to_owned()),
            (header::SET_COOKIE, session.set_cookie()),
            (header::CACHE_CONTROL, "no-store".to_owned()),
            (header::REFERRER_POLICY, "no-referrer".to_owned()),
        ],
    )
        .into_response()
}

/// 401, the same whatever was or was not presented. A browser opening a viewer page gets a
/// page that says how to open it; everything else gets one line. Both name the token file,
/// never the token.
pub fn unauthorized(request: &Request, token_file: &Path) -> Response {
    let headers = [
        (header::WWW_AUTHENTICATE, "Bearer realm=\"wayai\""),
        (header::CACHE_CONTROL, "no-store"),
    ];
    let token_file = token_file.display().to_string();
    if is_page_navigation(request) {
        let page = Html(sign_in_page(&token_file));
        return (StatusCode::UNAUTHORIZED, headers, page).into_response();
    }
    let body = format!(
        "wayai: authentication required. Send `Authorization: Bearer <token>`; \
         the token is in {token_file}\n"
    );
    (StatusCode::UNAUTHORIZED, headers, body).into_response()
}

/// A browser loading a viewer page, as opposed to a script, a WebSocket or an MCP client.
fn is_page_navigation(request: &Request) -> bool {
    let accepts_html = request
        .headers()
        .get(header::ACCEPT)
        .and_then(|accept| accept.to_str().ok())
        .is_some_and(|accept| accept.contains("text/html"));
    request.method() == Method::GET
        && is_viewer_path(request.uri().path())
        && !request.headers().contains_key(header::UPGRADE)
        && accepts_html
}

fn sign_in_page(token_file: &str) -> String {
    let token_file = escape(token_file);
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>wayai: token needed</title>\n</head>\n<body>\n\
         <h1>This wayai viewer needs its token</h1>\n\
         <p>Run <code>wayai --print-url</code> on the machine wayai runs on (with the same \
         <code>--listen</code> and <code>--token-file</code> options, if it was started with \
         any) and open the address it prints. It is this page with \
         <code>?token=&lt;token&gt;</code> added.</p>\n\
         <p>The token is kept in <code>{token_file}</code>. The address works until that file \
         changes; this browser has to open it again after wayai restarts.</p>\n\
         </body>\n</html>\n"
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_view_and_what_is_below_it_is_the_viewer() {
        assert!(is_viewer_path("/view"));
        assert!(is_viewer_path("/view/ws"));
        assert!(!is_viewer_path("/viewer"));
        assert!(!is_viewer_path("/mcp"));
        assert!(!is_viewer_path("/"));
    }

    #[test]
    fn the_page_escapes_the_path_it_shows() {
        let page = sign_in_page("/tmp/<b>&\"x\"/token");

        assert!(page.contains("/tmp/&lt;b&gt;&amp;&quot;x&quot;/token"));
        assert!(!page.contains("<b>"));
    }
}

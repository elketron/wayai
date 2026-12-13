//! Extracting an optional named session from an MCP `initialize` HTTP request.

use axum::http::request::Parts;
use rmcp::model::Extensions;

/// Header alternative to `?session=NAME`.
const SESSION_HEADER: &str = "x-wayai-session";

/// Reads the requested session name from `?session=NAME` on the HTTP URI, falling back to
/// the `X-Wayai-Session` header. Empty values are treated as unspecified (ephemeral session).
pub(crate) fn requested_name(extensions: &Extensions) -> Option<String> {
    let parts = extensions.get::<Parts>()?;
    if let Some(name) = query_session(parts.uri.query()) {
        return Some(name);
    }
    let header = parts.headers.get(SESSION_HEADER)?.to_str().ok()?.trim();
    (!header.is_empty()).then(|| header.to_owned())
}

fn query_session(query: Option<&str>) -> Option<String> {
    let query = query?;
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if key != "session" {
            continue;
        }
        let decoded = percent_decode(value);
        let trimmed = decoded.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(byte) = hex_byte(bytes[i + 1], bytes[i + 2])
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_byte(hi: u8, lo: u8) -> Option<u8> {
    Some((hex_nibble(hi)? << 4) | hex_nibble(lo)?)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_query_param() {
        assert_eq!(
            query_session(Some("session=android")),
            Some("android".into())
        );
        assert_eq!(
            query_session(Some("foo=1&session=my-app_2&bar=3")),
            Some("my-app_2".into())
        );
        assert_eq!(query_session(Some("session=")), None);
        assert_eq!(query_session(Some("other=1")), None);
        assert_eq!(query_session(None), None);
    }

    #[test]
    fn decodes_percent_escapes() {
        assert_eq!(query_session(Some("session=dev%2D1")), Some("dev-1".into()));
    }
}

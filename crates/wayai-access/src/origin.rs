use std::net::Ipv6Addr;

use axum::http::{HeaderMap, header};

/// The scheme of wayai's listener: plain HTTP.
const LISTENER_SCHEME: &str = "http";

/// A web origin: scheme, host and port, normalised so that equal origins compare equal
/// (lower case, a scheme's default port left out, IPv6 literals in their canonical form).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    scheme: String,
    host: String,
    /// `None` when it is the scheme's default port.
    port: Option<u16>,
}

impl Origin {
    /// The origin an `Origin` header names: exactly `scheme://host[:port]`. `None` for
    /// `null` and anything else that is not one.
    #[must_use]
    pub fn from_header(value: &str) -> Option<Self> {
        let (scheme, authority) = value.split_once("://")?;
        let valid_scheme = scheme.starts_with(|first: char| first.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'));
        if !valid_scheme {
            return None;
        }
        Self::new(&scheme.to_ascii_lowercase(), authority)
    }

    /// The origin a request was addressed to: the listener's scheme and the request's
    /// `Host` header. `None` if the header is not `host[:port]`.
    #[must_use]
    pub fn addressed_by(host_header: &str) -> Option<Self> {
        Self::new(LISTENER_SCHEME, host_header)
    }

    fn new(scheme: &str, authority: &str) -> Option<Self> {
        let (host, port) = split_port(authority)?;
        let host = normal_host(host)?;
        let port = port.filter(|&port| Some(port) != default_port(scheme));
        Some(Self {
            scheme: scheme.to_owned(),
            host,
            port,
        })
    }
}

/// Whether a request's headers allow it under the same-origin rule: no `Origin` header at
/// all (not a cross-origin browser request), or exactly one that names the origin the request
/// was addressed to.
#[must_use]
pub fn allows(headers: &HeaderMap) -> bool {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let Some(origin) = origins.next() else {
        return true;
    };
    if origins.next().is_some() {
        return false;
    }
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    is_same(origin.to_str().ok(), host)
}

fn is_same(origin_header: Option<&str>, host_header: Option<&str>) -> bool {
    let origin = origin_header.and_then(Origin::from_header);
    let addressed = host_header.and_then(Origin::addressed_by);
    origin.is_some() && origin == addressed
}

/// Splits `host[:port]`; an IPv6 host stays in its brackets. `None` if the port is not a
/// number.
fn split_port(authority: &str) -> Option<(&str, Option<u16>)> {
    let (host, port) = match authority.strip_prefix('[') {
        Some(_) => {
            let end = authority.find(']')?;
            let (host, rest) = authority.split_at(end + 1);
            (
                host,
                rest.strip_prefix(':')
                    .or(Some(rest).filter(|r| r.is_empty()))?,
            )
        }
        None => authority.rsplit_once(':').unwrap_or((authority, "")),
    };
    if port.is_empty() {
        // "host:" names no port; only a bare host may leave it out.
        return (!authority.ends_with(':')).then_some((host, None));
    }
    let digits_only = port.bytes().all(|byte| byte.is_ascii_digit());
    let port = port.parse().ok().filter(|_| digits_only)?;
    Some((host, Some(port)))
}

/// A host name in lower case, or an IPv6 literal in canonical form. `None` for anything
/// that cannot be a host (empty, user info, paths, spaces).
fn normal_host(host: &str) -> Option<String> {
    if let Some(bracketed) = host.strip_prefix('[') {
        let address: Ipv6Addr = bracketed.strip_suffix(']')?.parse().ok()?;
        return Some(format!("[{address}]"));
    }
    let valid = !host.is_empty()
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'));
    valid.then(|| host.to_ascii_lowercase())
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(origin: &str, host: &str) -> bool {
        is_same(Some(origin), Some(host))
    }

    #[test]
    fn the_same_origin_is_allowed() {
        assert!(same("http://127.0.0.1:7878", "127.0.0.1:7878"));
        assert!(same("http://localhost:7878", "localhost:7878"));
    }

    #[test]
    fn a_different_port_is_refused() {
        assert!(!same("http://127.0.0.1:3000", "127.0.0.1:7878"));
        assert!(!same("http://127.0.0.1", "127.0.0.1:7878"));
        assert!(!same("http://127.0.0.1:7878", "127.0.0.1"));
    }

    #[test]
    fn a_different_host_is_refused() {
        assert!(!same("http://evil.example:7878", "127.0.0.1:7878"));
        assert!(!same("http://localhost:7878", "127.0.0.1:7878"));
        assert!(!same(
            "http://127.0.0.1.evil.example:7878",
            "127.0.0.1:7878"
        ));
        assert!(!same("http://[::1]:7878", "127.0.0.1:7878"));
    }

    #[test]
    fn a_different_scheme_is_refused() {
        assert!(!same("https://127.0.0.1:7878", "127.0.0.1:7878"));
        assert!(!same("https://localhost", "localhost"));
        assert!(!same("chrome-extension://abcdef", "abcdef"));
        assert!(!same("file://", "127.0.0.1:7878"));
    }

    #[test]
    fn null_is_refused() {
        assert!(!same("null", "127.0.0.1:7878"));
        assert!(!same("null", "null"));
    }

    #[test]
    fn malformed_origins_are_refused() {
        for origin in [
            "",
            "127.0.0.1:7878",
            "http://",
            "http:/127.0.0.1:7878",
            "http://127.0.0.1:7878/",
            "http://127.0.0.1:7878/view",
            "http://127.0.0.1:7878?x=1",
            "http://user@127.0.0.1:7878",
            "http://127.0.0.1:port",
            "http://127.0.0.1:",
            "http://127.0.0.1:+7878",
            "http://127.0.0.1:99999",
            "http://127.0.0.1:7878, http://evil.example",
            "http://127.0.0.1:7878 ",
            "://127.0.0.1:7878",
            "1http://127.0.0.1:7878",
            "http://[::1:7878",
            "http://[::1]x:7878",
            "http://[not-an-address]:7878",
        ] {
            assert!(!same(origin, "127.0.0.1:7878"), "{origin:?}");
            assert_eq!(Origin::from_header(origin), None, "{origin:?}");
        }
    }

    #[test]
    fn a_malformed_or_missing_host_is_refused_when_an_origin_is_sent() {
        assert!(!is_same(Some("http://127.0.0.1:7878"), None));
        for host in [
            "",
            "127.0.0.1:",
            "127.0.0.1:x",
            "a b",
            "user@127.0.0.1:7878",
        ] {
            assert!(!same("http://127.0.0.1:7878", host), "{host:?}");
        }
    }

    #[test]
    fn ipv6_literals_compare_by_address() {
        assert!(same("http://[::1]:7878", "[::1]:7878"));
        assert!(same("http://[0:0:0:0:0:0:0:1]:7878", "[::1]:7878"));
        assert!(same("http://[::1]", "[::1]:80"));
        assert!(!same("http://[::2]:7878", "[::1]:7878"));
        assert!(!same("http://[::1]:7879", "[::1]:7878"));
    }

    #[test]
    fn scheme_and_host_ignore_case() {
        assert!(same("HTTP://LocalHost:7878", "localhost:7878"));
        assert!(same("http://localhost:7878", "LOCALHOST:7878"));
        assert!(same("http://[::ABCD]:7878", "[::abcd]:7878"));
    }

    #[test]
    fn default_ports_may_be_left_out_on_either_side() {
        assert!(same("http://localhost", "localhost"));
        assert!(same("http://localhost:80", "localhost"));
        assert!(same("http://localhost", "localhost:80"));
        assert!(!same("http://localhost:443", "localhost"));
        assert!(!same("https://localhost:443", "localhost:443"));
    }

    fn headers(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(name, value.parse().unwrap());
        }
        headers
    }

    #[test]
    fn a_request_without_an_origin_is_allowed() {
        assert!(allows(&headers(&[(header::HOST, "127.0.0.1:7878")])));
        assert!(allows(&headers(&[])));
    }

    #[test]
    fn headers_are_judged_by_their_origin_and_host() {
        let host = (header::HOST, "127.0.0.1:7878");
        let own = (header::ORIGIN, "http://127.0.0.1:7878");
        let foreign = (header::ORIGIN, "http://evil.example");

        assert!(allows(&headers(&[host.clone(), own.clone()])));
        assert!(!allows(&headers(&[host.clone(), foreign.clone()])));
        assert!(!allows(&headers(&[host.clone(), (header::ORIGIN, "null")])));
        assert!(
            !allows(&headers(std::slice::from_ref(&own))),
            "no Host to compare with"
        );
        assert!(
            !allows(&headers(&[host, own, foreign])),
            "two Origin headers are never one origin"
        );
    }
}

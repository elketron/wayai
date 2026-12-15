//! The `token` parameter of a viewer URL.

const PARAMETER: &str = "token";

/// The value of the first `token` parameter in a query string.
#[must_use]
pub fn token(query: &str) -> Option<&str> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(name, value)| (name == PARAMETER).then_some(value))
}

/// The query string with every `token` parameter removed and the rest untouched.
#[must_use]
pub fn without_token(query: &str) -> String {
    query
        .split('&')
        .filter(|pair| !pair.is_empty() && pair.split('=').next() != Some(PARAMETER))
        .collect::<Vec<_>>()
        .join("&")
}

/// Where to send a browser that opened `path?query` with the token: the same page without
/// the token, named relative to itself so it also holds behind a proxy's path prefix.
#[must_use]
pub fn same_page_without_token(path: &str, query: &str) -> String {
    let page = path.rsplit('/').next().filter(|page| !page.is_empty());
    let page = page.unwrap_or(".");
    let rest = without_token(query);
    if rest.is_empty() {
        return page.to_owned();
    }
    format!("{page}?{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_token_wherever_it_stands() {
        assert_eq!(token("token=abc"), Some("abc"));
        assert_eq!(token("bare=1&token=abc&drive=0"), Some("abc"));
        assert_eq!(token("token="), Some(""));
        assert_eq!(token("bare=1"), None);
        assert_eq!(token("tokens=abc&xtoken=abc&token"), None);
        assert_eq!(token(""), None);
    }

    #[test]
    fn removing_the_token_keeps_the_other_parameters_in_order() {
        assert_eq!(without_token("token=abc"), "");
        assert_eq!(without_token("bare=1&token=abc&drive=0"), "bare=1&drive=0");
        assert_eq!(without_token("token=a&x=%20y&token=b"), "x=%20y");
        assert_eq!(without_token("tokens=abc"), "tokens=abc");
    }

    #[test]
    fn the_redirect_names_the_same_page_relatively() {
        assert_eq!(same_page_without_token("/view", "token=abc"), "view");
        assert_eq!(
            same_page_without_token("/view", "bare=1&token=abc&drive=0"),
            "view?bare=1&drive=0"
        );
        assert_eq!(
            same_page_without_token("/view/recordings", "token=abc"),
            "recordings"
        );
        assert_eq!(
            same_page_without_token("/view/recordings/demo", "token=abc&t=3"),
            "demo?t=3"
        );
        assert_eq!(same_page_without_token("/view/", "token=abc"), ".");
    }
}

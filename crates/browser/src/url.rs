//! Minimal URL sanitizer for browser events.
//!
//! Only `http` and `https` URLs are accepted. The stored form keeps scheme,
//! host, port and path; user name/password, query string and fragment are
//! removed because they often carry search terms, tokens or form values.

/// A sanitized URL and its host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanUrl {
    pub url: String,
    pub domain: String,
}

/// Longest URL accepted before sanitizing.
pub const MAX_URL_CHARS: usize = 4096;
/// Longest stored URL.
pub const MAX_STORED_URL_CHARS: usize = 2048;

fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return !inner.is_empty()
            && inner
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.');
    }
    host.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
        && !host.starts_with('.')
}

/// Sanitize `raw`, or `None` if it is not an http(s) URL we record.
pub fn sanitize(raw: &str) -> Option<CleanUrl> {
    if raw.chars().count() > MAX_URL_CHARS || raw.chars().any(char::is_control) {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    // Cut the fragment, then the query.
    let rest = rest.split('#').next().unwrap_or_default();
    let rest = rest.split('?').next().unwrap_or_default();
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    // Drop credentials.
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let (host, port) = if host_port.starts_with('[') {
        let i = host_port.find(']')?;
        (&host_port[..=i], host_port[i + 1..].strip_prefix(':'))
    } else {
        match host_port.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (host_port, None),
        }
    };
    let host = host.to_ascii_lowercase();
    if !valid_host(&host) {
        return None;
    }
    let port = match port {
        Some("") | None => None,
        Some(p) if p.len() <= 5 && p.chars().all(|c| c.is_ascii_digit()) => Some(p),
        Some(_) => return None,
    };
    let mut url = format!("{scheme}://{host}");
    if let Some(p) = port {
        url.push(':');
        url.push_str(p);
    }
    url.push_str(path);
    if url.chars().count() > MAX_STORED_URL_CHARS {
        url = url.chars().take(MAX_STORED_URL_CHARS).collect();
    }
    let domain = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    Some(CleanUrl { url, domain })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(raw: &str) -> Option<(String, String)> {
        sanitize(raw).map(|c| (c.url, c.domain))
    }

    #[test]
    fn keeps_scheme_host_port_path_only() {
        assert_eq!(
            s("https://www.Example.com/a/b?q=secret&token=1#frag"),
            Some(("https://www.example.com/a/b".into(), "example.com".into()))
        );
        assert_eq!(
            s("http://user:pass@intranet.local:8080/x"),
            Some((
                "http://intranet.local:8080/x".into(),
                "intranet.local".into()
            ))
        );
        assert_eq!(
            s("https://example.com"),
            Some(("https://example.com/".into(), "example.com".into()))
        );
        assert_eq!(
            s("https://[::1]:3000/p?x"),
            Some(("https://[::1]:3000/p".into(), "[::1]".into()))
        );
        assert_eq!(
            s("https://example.com#only-fragment"),
            Some(("https://example.com/".into(), "example.com".into()))
        );
    }

    #[test]
    fn refuses_other_schemes_and_malformed_input() {
        for raw in [
            "chrome://settings",
            "chrome-extension://abc/popup.html",
            "file:///C:/secret.txt",
            "about:blank",
            "javascript:alert(1)",
            "data:text/html,hi",
            "ftp://example.com/",
            "https://",
            "https://exa mple.com/",
            "https://example.com:99999999/",
            "https://example.com/\n",
            "https://[::1/",
            "not a url",
        ] {
            assert_eq!(sanitize(raw), None, "{raw}");
        }
        let long = format!("https://example.com/{}", "a".repeat(5000));
        assert_eq!(sanitize(&long), None);
    }

    #[test]
    fn long_paths_are_truncated() {
        let raw = format!("https://example.com/{}", "a".repeat(3000));
        assert_eq!(
            sanitize(&raw).unwrap().url.chars().count(),
            MAX_STORED_URL_CHARS
        );
    }
}

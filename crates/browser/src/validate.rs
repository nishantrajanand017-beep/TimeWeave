//! Validation of untrusted browser events.

use dtm_core::time::Timestamp;

use crate::protocol::{EventIn, EventKind, Outcome, PROTOCOL_VERSION};
use crate::url::sanitize;

/// Longest stored page title (characters).
pub const MAX_TITLE_CHARS: usize = 512;
/// Accepted difference between the browser's and the app's clock.
pub const MAX_CLOCK_SKEW_MS: i64 = 5 * 60 * 1000;

/// A browser event that passed validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidEvent {
    pub kind: EventKind,
    pub url: String,
    pub domain: String,
    pub title: String,
    pub occurred_at: Timestamp,
}

/// Validate and sanitize an event received at `now`.
pub fn validate_event(e: &EventIn, now: Timestamp) -> Result<ValidEvent, Outcome> {
    if e.v != PROTOCOL_VERSION || e.tab_id < 0 {
        return Err(Outcome::Rejected);
    }
    // The extension never runs in incognito; refuse anyway.
    if e.incognito {
        return Err(Outcome::Excluded);
    }
    if (e.ts - now.0).abs() > MAX_CLOCK_SKEW_MS {
        return Err(Outcome::Rejected);
    }
    let clean = sanitize(&e.url).ok_or(Outcome::Rejected)?;
    let title: String = e
        .title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TITLE_CHARS)
        .collect::<String>()
        .trim()
        .to_owned();
    Ok(ValidEvent {
        kind: e.kind,
        url: clean.url,
        domain: clean.domain,
        title,
        // Never in the future relative to the app.
        occurred_at: Timestamp(e.ts.min(now.0)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(url: &str) -> EventIn {
        EventIn {
            v: 1,
            kind: EventKind::Navigation,
            url: url.into(),
            title: " Example\tpage ".into(),
            tab_id: 3,
            incognito: false,
            ts: 1_000_000,
        }
    }

    #[test]
    fn accepts_and_cleans_a_normal_event() {
        let v = validate_event(&event("https://example.com/p?q=1"), Timestamp(1_000_500)).unwrap();
        assert_eq!(v.url, "https://example.com/p");
        assert_eq!(v.domain, "example.com");
        assert_eq!(v.title, "Example page");
        assert_eq!(v.occurred_at, Timestamp(1_000_000));
    }

    #[test]
    fn refuses_incognito_wrong_version_skew_and_bad_urls() {
        let now = Timestamp(1_000_000);
        let mut e = event("https://example.com/");
        e.incognito = true;
        assert_eq!(validate_event(&e, now), Err(Outcome::Excluded));
        let mut e = event("https://example.com/");
        e.v = 2;
        assert_eq!(validate_event(&e, now), Err(Outcome::Rejected));
        let mut e = event("https://example.com/");
        e.ts = now.0 + MAX_CLOCK_SKEW_MS + 1;
        assert_eq!(validate_event(&e, now), Err(Outcome::Rejected));
        let mut e = event("https://example.com/");
        e.tab_id = -1;
        assert_eq!(validate_event(&e, now), Err(Outcome::Rejected));
        assert_eq!(
            validate_event(&event("chrome://history"), now),
            Err(Outcome::Rejected)
        );
    }

    #[test]
    fn titles_are_bounded() {
        let mut e = event("https://example.com/");
        e.title = "x".repeat(5_000);
        let v = validate_event(&e, Timestamp(1_000_000)).unwrap();
        assert_eq!(v.title.chars().count(), MAX_TITLE_CHARS);
    }
}

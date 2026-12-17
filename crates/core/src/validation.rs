//! Input validators for native commands.
//!
//! Every Tauri command that accepts input must validate it with these
//! helpers (or stricter ones) before acting. Validators return
//! [`CoreError::InvalidInput`] naming the offending field.

use crate::error::{CoreError, CoreResult};

/// Trim and bound a free-text string. Rejects control characters other than
/// ordinary whitespace.
pub fn bounded_text(field: &'static str, value: &str, max_chars: usize) -> CoreResult<String> {
    let trimmed = value.trim();
    if trimmed.chars().count() > max_chars {
        return Err(CoreError::invalid(
            field,
            format!("must be at most {max_chars} characters"),
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    {
        return Err(CoreError::invalid(field, "contains control characters"));
    }
    Ok(trimmed.to_owned())
}

/// Like [`bounded_text`] but also rejects empty input.
pub fn non_empty_text(field: &'static str, value: &str, max_chars: usize) -> CoreResult<String> {
    let text = bounded_text(field, value, max_chars)?;
    if text.is_empty() {
        return Err(CoreError::invalid(field, "must not be empty"));
    }
    Ok(text)
}

/// Validate an integer lies in `min..=max`.
pub fn in_range(field: &'static str, value: i64, min: i64, max: i64) -> CoreResult<i64> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(CoreError::invalid(
            field,
            format!("must be between {min} and {max}"),
        ))
    }
}

/// Validate a `[start, end)` time range in UTC ms.
pub fn time_range(start: i64, end: i64, max_span_ms: i64) -> CoreResult<(i64, i64)> {
    if start < 0 {
        return Err(CoreError::invalid("start", "must not be negative"));
    }
    if end <= start {
        return Err(CoreError::invalid("end", "must be after start"));
    }
    if end - start > max_span_ms {
        return Err(CoreError::invalid("end", "range is too large"));
    }
    Ok((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_text_trims_and_limits() {
        assert_eq!(bounded_text("q", "  hi  ", 10).unwrap(), "hi");
        assert!(bounded_text("q", "abcdef", 5).is_err());
    }

    #[test]
    fn rejects_control_characters() {
        assert!(bounded_text("q", "a\u{0}b", 10).is_err());
        assert!(bounded_text("q", "a\tb", 10).is_ok());
    }

    #[test]
    fn non_empty_rejects_blank() {
        assert!(non_empty_text("q", "   ", 10).is_err());
    }

    #[test]
    fn range_checks() {
        assert!(in_range("limit", 5, 1, 10).is_ok());
        assert!(in_range("limit", 0, 1, 10).is_err());
        assert!(time_range(10, 5, 100).is_err());
        assert!(time_range(0, 1_000, 100).is_err());
        assert!(time_range(0, 50, 100).is_ok());
    }
}

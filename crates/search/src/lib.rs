//! Search.
//!
//! Two retrieval paths, merged by the application layer:
//!
//! * **Keyword** — SQLite FTS5 over titles, paths, URLs and summaries.
//! * **Semantic** — local embeddings (via `dtm-ai`) compared against stored
//!   vectors, for natural-language "what was I doing when…" queries.
//!
//! Phase 0 defines and validates the query model only.

use dtm_core::error::CoreResult;
use dtm_core::event::EventSource;
use dtm_core::validation;
use serde::{Deserialize, Serialize};

/// Maximum characters in a search query.
pub const MAX_QUERY_CHARS: usize = 500;
/// Maximum results per page.
pub const MAX_LIMIT: i64 = 200;

/// A validated search request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    pub text: String,
    #[serde(default)]
    pub sources: Vec<EventSource>,
    pub limit: u32,
}

impl SearchQuery {
    /// Validate untrusted input (e.g. from the frontend).
    pub fn parse(text: &str, sources: Vec<EventSource>, limit: i64) -> CoreResult<Self> {
        let text = validation::non_empty_text("text", text, MAX_QUERY_CHARS)?;
        let limit = validation::in_range("limit", limit, 1, MAX_LIMIT)?;
        Ok(Self {
            text,
            sources,
            // Bounded by MAX_LIMIT above, so the conversion cannot fail.
            limit: u32::try_from(limit).unwrap_or(1),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_validates() {
        assert!(SearchQuery::parse("  ", vec![], 10).is_err());
        assert!(SearchQuery::parse("q", vec![], 0).is_err());
        let q = SearchQuery::parse("  report  ", vec![EventSource::FileSystem], 20).unwrap();
        assert_eq!(q.text, "report");
        assert_eq!(q.limit, 20);
    }
}

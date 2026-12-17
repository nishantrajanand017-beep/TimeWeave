use dtm_core::error::CoreError;
use dtm_core::event::EventSource;
use dtm_search::SearchQuery;

use crate::error::CommandResult;

/// Search stored activity. Phase 0 validates input, then reports that
/// search is not implemented.
#[tauri::command]
pub fn search_activity(
    text: String,
    sources: Vec<EventSource>,
    limit: i64,
) -> CommandResult<Vec<dtm_core::ActivityEvent>> {
    let _query = SearchQuery::parse(&text, sources, limit)?;
    Err(CoreError::NotImplemented { feature: "search" }.into())
}

#[cfg(test)]
mod tests {
    use dtm_core::ErrorCode;

    use super::*;

    #[test]
    fn invalid_input_is_rejected_before_not_implemented() {
        let err = search_activity(String::new(), vec![], 10).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
        let err = search_activity("q".into(), vec![], 10).unwrap_err();
        assert_eq!(err.code, ErrorCode::NotImplemented);
    }
}

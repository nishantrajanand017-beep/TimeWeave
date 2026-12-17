//! Permanent deletion of recorded activity. Validation (range, confirmation
//! phrase, capture must not be recording) lives in `dtm_runtime`.

use dtm_storage::DeletionReport;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

/// Delete activity recorded in `[start, end)` (UTC ms).
#[tauri::command]
pub fn delete_activity_range(
    state: State<'_, AppState>,
    start: i64,
    end: i64,
) -> CommandResult<DeletionReport> {
    Ok(state.runtime()?.delete_activity_range(start, end)?)
}

/// Delete all recorded activity. `confirmation` must be `DELETE ALL`.
#[tauri::command]
pub fn delete_all_activity(
    state: State<'_, AppState>,
    confirmation: String,
) -> CommandResult<DeletionReport> {
    Ok(state.runtime()?.delete_all_activity(&confirmation)?)
}

//! Read-only activity queries. Validation lives in `dtm_runtime`.

use dtm_core::records::{ActivityRecord, ApplicationRecord, FileEventRecord};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub fn get_recent_activities(
    state: State<'_, AppState>,
    limit: i64,
) -> CommandResult<Vec<ActivityRecord>> {
    Ok(state.runtime()?.recent_activities(limit)?)
}

/// Activities overlapping `[start, end)` (UTC ms), optionally filtered.
#[tauri::command]
pub fn get_activities(
    state: State<'_, AppState>,
    start: i64,
    end: i64,
    app_id: Option<String>,
    project_id: Option<i64>,
    limit: i64,
) -> CommandResult<Vec<ActivityRecord>> {
    Ok(state
        .runtime()?
        .activities_in_range(start, end, app_id.as_deref(), project_id, limit)?)
}

#[tauri::command]
pub fn get_applications(state: State<'_, AppState>) -> CommandResult<Vec<ApplicationRecord>> {
    Ok(state.runtime()?.applications()?)
}

#[tauri::command]
pub fn get_file_events(
    state: State<'_, AppState>,
    start: i64,
    end: i64,
    project_id: Option<i64>,
    limit: i64,
) -> CommandResult<Vec<FileEventRecord>> {
    Ok(state
        .runtime()?
        .file_events(start, end, project_id, limit)?)
}

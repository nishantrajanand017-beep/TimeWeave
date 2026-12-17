//! Projects and their Git metadata.

use dtm_core::records::{GitEventRecord, ProjectRecord};
use tauri::{AppHandle, State, WebviewWindow};

use super::picker::pick_folder;
use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub fn list_projects(state: State<'_, AppState>) -> CommandResult<Vec<ProjectRecord>> {
    Ok(state.runtime()?.projects()?)
}

/// Ask the user to pick a project root and register it. `name` defaults to
/// the folder name. Returns `None` if the dialog was cancelled.
#[tauri::command]
pub async fn register_project(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    name: Option<String>,
) -> CommandResult<Option<ProjectRecord>> {
    let Some(path) = pick_folder(app, window, "Choose the project folder").await? else {
        return Ok(None);
    };
    let name = name.filter(|n| !n.trim().is_empty());
    Ok(Some(
        state.runtime()?.register_project(&path, name.as_deref())?,
    ))
}

#[tauri::command]
pub fn remove_project(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    Ok(state.runtime()?.remove_project(id)?)
}

#[tauri::command]
pub fn get_git_events(
    state: State<'_, AppState>,
    project_id: Option<i64>,
    limit: i64,
) -> CommandResult<Vec<GitEventRecord>> {
    Ok(state.runtime()?.git_events(project_id, limit)?)
}

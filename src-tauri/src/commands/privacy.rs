//! Privacy rules: product rules, approved/excluded folders and exclusions.

use dtm_core::records::PrivacyRuleRecord;
use dtm_privacy::{PRODUCT_RULES, ProductRule};
use tauri::{AppHandle, State, WebviewWindow};

use super::picker::pick_folder;
use crate::error::CommandResult;
use crate::state::AppState;

/// The permanent product rules (not configurable).
#[tauri::command]
pub fn get_privacy_rules() -> Vec<ProductRule> {
    PRODUCT_RULES.to_vec()
}

/// The user's own rules: approved folders, excluded folders, exclusions.
#[tauri::command]
pub fn list_privacy_rules(state: State<'_, AppState>) -> CommandResult<Vec<PrivacyRuleRecord>> {
    Ok(state.runtime()?.rules()?)
}

/// Ask the user to pick a folder and approve it for monitoring.
/// Returns `None` if the dialog was cancelled.
#[tauri::command]
pub async fn approve_folder(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CommandResult<Option<PrivacyRuleRecord>> {
    let Some(path) = pick_folder(app, window, "Choose a folder to monitor").await? else {
        return Ok(None);
    };
    Ok(Some(state.runtime()?.approve_folder(&path)?))
}

/// Ask the user to pick a folder (inside an approved one) to exclude.
#[tauri::command]
pub async fn exclude_folder(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CommandResult<Option<PrivacyRuleRecord>> {
    let Some(path) = pick_folder(app, window, "Choose a folder to exclude").await? else {
        return Ok(None);
    };
    Ok(Some(state.runtime()?.exclude_folder(&path)?))
}

#[tauri::command]
pub fn set_folder_enabled(
    state: State<'_, AppState>,
    id: i64,
    enabled: bool,
) -> CommandResult<PrivacyRuleRecord> {
    Ok(state.runtime()?.set_folder_enabled(id, enabled)?)
}

/// `kind` is `exclude_app` (executable name) or `exclude_title` (keyword).
#[tauri::command]
pub fn add_exclusion(
    state: State<'_, AppState>,
    kind: String,
    value: String,
) -> CommandResult<PrivacyRuleRecord> {
    Ok(state.runtime()?.add_exclusion(&kind, &value)?)
}

#[tauri::command]
pub fn remove_privacy_rule(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    Ok(state.runtime()?.remove_rule(id)?)
}

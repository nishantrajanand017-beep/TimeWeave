//! Capture lifecycle and settings.

use dtm_capture::CaptureStatus;
use dtm_runtime::CaptureSettings;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub fn get_capture_status(state: State<'_, AppState>) -> CommandResult<CaptureStatus> {
    Ok(state.runtime()?.capture_status())
}

#[tauri::command]
pub fn start_capture(state: State<'_, AppState>) -> CommandResult<CaptureStatus> {
    Ok(state.runtime()?.start_capture()?)
}

#[tauri::command]
pub fn pause_capture(state: State<'_, AppState>) -> CommandResult<CaptureStatus> {
    Ok(state.runtime()?.pause_capture()?)
}

#[tauri::command]
pub fn resume_capture(state: State<'_, AppState>) -> CommandResult<CaptureStatus> {
    Ok(state.runtime()?.resume_capture()?)
}

#[tauri::command]
pub fn stop_capture(state: State<'_, AppState>) -> CommandResult<CaptureStatus> {
    Ok(state.runtime()?.stop_capture()?)
}

#[tauri::command]
pub fn get_capture_settings(state: State<'_, AppState>) -> CommandResult<CaptureSettings> {
    Ok(state.runtime()?.capture_settings()?)
}

#[tauri::command]
pub fn update_capture_settings(
    state: State<'_, AppState>,
    settings: CaptureSettings,
) -> CommandResult<CaptureSettings> {
    Ok(state.runtime()?.update_capture_settings(settings)?)
}

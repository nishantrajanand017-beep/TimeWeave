//! User-initiated screenshots.
//!
//! `take_screenshot` is the only capture entry point and runs only when the
//! user clicks "Take screenshot". The app window is hidden for the capture so
//! the image shows what the user was looking at, then shown again.

use std::time::Duration;

use dtm_core::error::CoreError;
use dtm_core::records::ScreenshotRecord;
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Time for the window to disappear before the capture.
const HIDE_DELAY: Duration = Duration::from_millis(350);

#[tauri::command]
pub async fn take_screenshot<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
) -> CommandResult<ScreenshotRecord> {
    // The monitor the app window is on (physical pixels).
    let point = match (window.outer_position(), window.outer_size()) {
        (Ok(p), Ok(s)) => Some((
            p.x + i32::try_from(s.width / 2).unwrap_or(0),
            p.y + i32::try_from(s.height / 2).unwrap_or(0),
        )),
        _ => None,
    };
    let _ = window.hide();
    tokio_sleep(HIDE_DELAY).await;
    let handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<AppState>();
        state
            .runtime()
            .and_then(|rt| rt.take_screenshot(point).map_err(CommandError::from))
    })
    .await
    .map_err(|_| CommandError::from(CoreError::Internal("screenshot task failed".into())));
    let _ = window.show();
    let _ = window.set_focus();
    result?
}

async fn tokio_sleep(d: Duration) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(d)).await;
}

#[tauri::command]
pub fn list_screenshots(
    state: State<'_, AppState>,
    before_captured_at: Option<i64>,
    before_id: Option<i64>,
    limit: i64,
) -> CommandResult<Vec<ScreenshotRecord>> {
    let before = before_captured_at.zip(before_id);
    Ok(state.runtime()?.list_screenshots(before, limit)?)
}

/// PNG bytes (sent as binary, not JSON).
#[tauri::command]
pub fn get_screenshot_image(state: State<'_, AppState>, id: i64) -> CommandResult<Response> {
    Ok(Response::new(state.runtime()?.screenshot_png(id)?))
}

#[tauri::command]
pub fn delete_screenshot(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    Ok(state.runtime()?.delete_screenshot(id)?)
}

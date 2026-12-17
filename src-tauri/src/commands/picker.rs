//! Native folder picker.
//!
//! The frontend never sends a filesystem path. Commands that need a folder
//! open the OS folder dialog here, on the Rust side, and use whatever the
//! user picked (or nothing, if they cancelled). The JS dialog API is not
//! granted to the `WebView`.

use std::path::PathBuf;

use dtm_core::error::ErrorCode;
use tauri::{AppHandle, Runtime, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::error::{CommandError, CommandResult};

/// Show the folder dialog; `Ok(None)` when the user cancels.
pub async fn pick_folder<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    title: &'static str,
) -> CommandResult<Option<PathBuf>> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_parent(&window)
            .set_title(title)
            .blocking_pick_folder()
    })
    .await
    .map_err(|_| internal("the folder dialog failed"))?;
    match picked {
        None => Ok(None),
        Some(path) => path
            .into_path()
            .map(Some)
            .map_err(|_| internal("the selected location is not a local folder")),
    }
}

fn internal(message: &str) -> CommandError {
    CommandError {
        code: ErrorCode::InvalidInput,
        message: message.to_owned(),
    }
}

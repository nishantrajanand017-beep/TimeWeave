//! Backup, integrity check, retention and the diagnostics folders.
//!
//! The frontend never sends a path: the backup destination comes from the
//! native save dialog, and folders are opened by name ("data" or "logs").

use dtm_core::error::{CoreError, CoreResult, ErrorCode};
use dtm_runtime::{
    BackupReport, IntegrityReport, RetentionPreview, RetentionSettings, RetentionStatus, Runtime,
};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

async fn blocking<T, F>(app: AppHandle, f: F) -> CommandResult<T>
where
    T: Send + 'static,
    F: FnOnce(&Runtime) -> CoreResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        Ok(f(state.runtime()?)?)
    })
    .await
    .map_err(|e| CoreError::Internal(format!("task failed: {e}")))?
}

#[tauri::command]
pub async fn get_retention_status(app: AppHandle) -> CommandResult<RetentionStatus> {
    blocking(app, Runtime::retention_status).await
}

#[tauri::command]
pub async fn preview_retention(app: AppHandle, keep_days: i64) -> CommandResult<RetentionPreview> {
    blocking(app, move |rt| rt.preview_retention(keep_days)).await
}

#[tauri::command]
pub async fn set_retention(
    app: AppHandle,
    settings: RetentionSettings,
) -> CommandResult<RetentionStatus> {
    blocking(app, move |rt| rt.set_retention(settings)).await
}

#[tauri::command]
pub async fn check_database(app: AppHandle) -> CommandResult<IntegrityReport> {
    blocking(app, Runtime::check_database).await
}

/// Ask where to save a copy of the database; `None` if cancelled.
#[tauri::command]
pub async fn backup_database(
    app: AppHandle,
    window: WebviewWindow,
) -> CommandResult<Option<BackupReport>> {
    let today = &dtm_core::diag::utc_iso(dtm_core::time::Timestamp::now())[..10];
    let name = format!("digital-time-machine-backup-{today}.sqlite3");
    let dialog_app = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("Save a copy of the database")
            .set_file_name(name)
            .add_filter("SQLite database", &["sqlite3"])
            .blocking_save_file()
    })
    .await
    .map_err(|_| internal("the save dialog failed"))?;
    let Some(path) = picked else {
        return Ok(None);
    };
    let path = path
        .into_path()
        .map_err(|_| internal("the selected location is not a local file"))?;
    blocking(app, move |rt| rt.backup_database(&path).map(Some)).await
}

/// Open the data folder or the log folder in File Explorer.
#[tauri::command]
pub fn open_folder(app: AppHandle, which: String) -> CommandResult<()> {
    let data = crate::data_dir(&app).map_err(|e| internal(&e))?;
    let dir = match which.as_str() {
        "data" => data,
        "logs" => data.join(dtm_core::diag::LOG_DIR),
        _ => return Err(internal("unknown folder")),
    };
    std::fs::create_dir_all(&dir).map_err(|_| internal("the folder cannot be created"))?;
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(&dir)
            .spawn()
            .map_err(|_| internal("File Explorer could not be started"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        Err(CommandError {
            code: ErrorCode::UnsupportedPlatform,
            message: "opening folders is only available on Windows".into(),
        })
    }
}

fn internal(message: &str) -> CommandError {
    CommandError {
        code: ErrorCode::InvalidInput,
        message: message.to_owned(),
    }
}

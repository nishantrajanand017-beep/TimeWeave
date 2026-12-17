//! Chrome integration switches.

use dtm_runtime::BrowserStatus;
use tauri::{AppHandle, Manager, Runtime, State};

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

fn data_dir<R: Runtime>(app: &AppHandle<R>) -> CommandResult<std::path::PathBuf> {
    crate::data_dir(app).map_err(|e| internal(&e))
}

fn internal(message: &str) -> CommandError {
    CommandError::from(dtm_core::error::CoreError::Internal(message.to_owned()))
}

#[tauri::command]
pub fn get_browser_status<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
) -> CommandResult<BrowserStatus> {
    #[cfg(windows)]
    let registered = crate::browser_host::is_registered(&data_dir(&app)?);
    #[cfg(not(windows))]
    let registered = {
        let _ = &app;
        false
    };
    // Shipped as a bundle resource (`resources` in tauri.conf.json).
    let folder = app
        .path()
        .resource_dir()
        .ok()
        .map(|d| d.join("extension").join("chrome"))
        .filter(|d| d.join("manifest.json").is_file())
        .map(|d| d.to_string_lossy().trim_start_matches(r"\\?\").to_owned());
    Ok(state.runtime()?.browser_status(registered, folder)?)
}

/// Turn the integration on (register the host with Chrome, open the local
/// connection) or off (remove both).
#[tauri::command]
pub fn set_browser_integration<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    enabled: bool,
) -> CommandResult<BrowserStatus> {
    let rt = state.runtime()?;
    let dir = data_dir(&app)?;
    #[cfg(windows)]
    {
        if enabled {
            crate::browser_host::register(&dir).map_err(|e| internal(&e))?;
            state.start_browser_pipe(&app).map_err(|e| internal(&e))?;
        } else {
            state.stop_browser_pipe();
            crate::browser_host::unregister(&dir).map_err(|e| internal(&e))?;
        }
    }
    #[cfg(not(windows))]
    {
        let _ = &dir;
        if enabled {
            return Err(CommandError::from(
                dtm_core::error::CoreError::UnsupportedPlatform {
                    feature: "browser integration",
                    platform: "this operating system",
                },
            ));
        }
    }
    rt.set_browser_enabled(enabled)?;
    get_browser_status(app, state)
}

#[tauri::command]
pub fn set_browser_paused<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    paused: bool,
) -> CommandResult<BrowserStatus> {
    let rt = state.runtime()?;
    if !rt.browser_settings().enabled {
        return Err(CommandError::from(dtm_core::error::CoreError::invalid(
            "paused",
            "turn the browser integration on first",
        )));
    }
    rt.set_browser_paused(paused)?;
    get_browser_status(app, state)
}

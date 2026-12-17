//! Tauri application shell.
//!
//! This crate only wires things together: it builds shared [`state::AppState`],
//! registers IPC [`commands`], and starts the Tauri runtime. Domain logic
//! lives in the `crates/` workspace members (composed by `dtm-runtime`).
//!
//! ## Capture lifecycle (explicit by design)
//!
//! * Capture never starts automatically; the user starts it in the UI.
//! * Capture lives exactly as long as the application process. There is no
//!   tray icon or background service: closing the main window exits the app,
//!   and the exit handler stops capture (closing the open activity and
//!   session with reason `stopped`) before the process ends.
//! * If the process is killed, the next launch closes the dangling activity
//!   at the last heartbeat with reason `interrupted`.
//! * Only one instance runs. Launching the app again focuses the existing
//!   window instead of starting a second recorder on the same database
//!   (which would also mark the first instance's open activity as
//!   interrupted).

mod browser_host;
mod commands;
mod error;
mod state;

use tauri::{Manager, RunEvent};

/// Where the database, screenshots and browser host manifest live: the
/// per-user app data folder, unless `DTM_DATA_DIR` names another absolute
/// folder (used to test the installed app against a copy of the data).
pub(crate) fn data_dir<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<std::path::PathBuf, String> {
    if let Some(dir) = std::env::var_os("DTM_DATA_DIR").map(std::path::PathBuf::from)
        && dir.is_absolute()
    {
        return Ok(dir);
    }
    app.path()
        .app_data_dir()
        .map_err(|e| format!("no app data folder: {e}"))
}

/// Open the data folder, start the log and the runtime, and restore the
/// browser connection if the user had turned it on.
#[allow(
    clippy::unnecessary_wraps,
    reason = "signature required by Tauri's setup hook"
)]
fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let platform = dtm_platform::current();
    let runtime = data_dir(app.handle()).and_then(|dir| {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        // Diagnostics: fixed messages, numbers and error codes only.
        if dtm_core::diag::init(&dir).is_ok() {
            dtm_core::diag::install_panic_hook();
        }
        dtm_core::diag::info(
            "app",
            concat!("started version ", env!("CARGO_PKG_VERSION")),
            &[],
        );
        dtm_runtime::Runtime::new(&dir, platform.clone()).map_err(|e| {
            dtm_core::diag::failure("app", "database could not be opened", &e);
            e.to_string()
        })
    });
    let enabled = runtime
        .as_ref()
        .is_ok_and(|rt| rt.browser_settings().enabled);
    app.manage(state::AppState::new(platform, runtime));
    // Keep a previously enabled browser integration working (the
    // executable may have moved after an upgrade).
    #[cfg(windows)]
    if enabled {
        let state = app.state::<state::AppState>();
        if let Ok(dir) = data_dir(app.handle()) {
            let _ = browser_host::register(&dir);
        }
        let _ = state.start_browser_pipe(app.handle());
    }
    #[cfg(not(windows))]
    let _ = enabled;
    Ok(())
}

/// Build and run the desktop application.
///
/// # Panics
///
/// Panics if the Tauri runtime fails to start (e.g. `WebView2` is missing),
/// which is unrecoverable for a desktop app.
#[allow(
    clippy::expect_used,
    reason = "startup failure is unrecoverable for a desktop app"
)]
pub fn run() {
    if let Some(origin) = browser_host::host_origin_from_args() {
        // Started by Chrome as the native-messaging host: no window.
        std::process::exit(browser_host::run_host(&origin));
    }
    let app = tauri::Builder::default()
        // Must be the first plugin so a second launch exits before doing anything.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| setup(app))
        .invoke_handler(tauri::generate_handler![
            commands::system::get_app_info,
            commands::system::get_subsystem_status,
            commands::system::get_database_info,
            commands::privacy::get_privacy_rules,
            commands::privacy::list_privacy_rules,
            commands::privacy::approve_folder,
            commands::privacy::exclude_folder,
            commands::privacy::set_folder_enabled,
            commands::privacy::add_exclusion,
            commands::privacy::remove_privacy_rule,
            commands::capture::get_capture_status,
            commands::capture::start_capture,
            commands::capture::pause_capture,
            commands::capture::resume_capture,
            commands::capture::stop_capture,
            commands::capture::get_capture_settings,
            commands::capture::update_capture_settings,
            commands::activity::get_recent_activities,
            commands::activity::get_activities,
            commands::activity::get_applications,
            commands::activity::get_file_events,
            commands::projects::list_projects,
            commands::projects::register_project,
            commands::projects::remove_project,
            commands::projects::get_git_events,
            commands::data::delete_activity_range,
            commands::data::delete_all_activity,
            commands::timeline::query_activities,
            commands::timeline::get_activity_buckets,
            commands::timeline::get_sessions,
            commands::timeline::get_activity_detail,
            commands::timeline::get_browser_events,
            commands::timeline::get_analytics,
            commands::graph::get_knowledge_graph,
            commands::screenshots::take_screenshot,
            commands::screenshots::list_screenshots,
            commands::screenshots::get_screenshot_image,
            commands::screenshots::delete_screenshot,
            commands::browser::get_browser_status,
            commands::browser::set_browser_integration,
            commands::browser::set_browser_paused,
            commands::search::search_activity,
            commands::ai::get_ai_status,
            commands::ai::set_ai_settings,
            commands::ai::rebuild_ai_index,
            commands::ai::search_hybrid,
            commands::ai::summarize_activity,
            commands::ai::ask_memory,
            commands::maintenance::get_retention_status,
            commands::maintenance::preview_retention,
            commands::maintenance::set_retention,
            commands::maintenance::check_database,
            commands::maintenance::backup_database,
            commands::maintenance::open_folder,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Digital Time Machine");

    app.run(|handle, event| {
        if let RunEvent::Exit = event
            && let Some(state) = handle.try_state::<state::AppState>()
        {
            state.shutdown();
        }
    });
}

//! Process-wide application state, managed by Tauri.
//!
//! The [`Runtime`] is created in Tauri's `setup` hook because the database
//! location (the per-user app data folder) is only known once the app handle
//! exists. If the database cannot be opened, the app still starts so the UI
//! can show the error; every data command then returns a `storage` error.

use std::sync::Arc;

use dtm_core::error::ErrorCode;
use dtm_platform::PlatformAdapter;
use dtm_runtime::Runtime;

use crate::error::{CommandError, CommandResult};

pub struct AppState {
    pub platform: Arc<dyn PlatformAdapter>,
    runtime: Result<Runtime, String>,
    /// Local connection for the browser extension, while enabled.
    #[cfg(windows)]
    browser_pipe: std::sync::Mutex<Option<crate::browser_host::Pipe>>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("runtime_ok", &self.runtime.is_ok())
            .finish_non_exhaustive()
    }
}

impl AppState {
    pub fn new(platform: Arc<dyn PlatformAdapter>, runtime: Result<Runtime, String>) -> Self {
        Self {
            platform,
            runtime,
            #[cfg(windows)]
            browser_pipe: std::sync::Mutex::new(None),
        }
    }

    /// Open the browser pipe (idempotent). Messages are handled by the
    /// runtime held in this state.
    #[cfg(windows)]
    pub fn start_browser_pipe<R: tauri::Runtime>(
        &self,
        app: &tauri::AppHandle<R>,
    ) -> Result<(), String> {
        use tauri::Manager;
        let mut pipe = self
            .browser_pipe
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pipe.is_some() {
            return Ok(());
        }
        let handle = app.clone();
        *pipe = Some(crate::browser_host::start_pipe(move |line| {
            match handle
                .try_state::<AppState>()
                .map(|s| s.runtime().map(|rt| rt.handle_browser_message(line)))
            {
                Some(Ok(reply)) => reply,
                _ => r#"{"ok":false,"error":"app_unavailable"}"#.to_owned(),
            }
        })?);
        Ok(())
    }

    #[cfg(windows)]
    pub fn stop_browser_pipe(&self) {
        let pipe = self
            .browser_pipe
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        drop(pipe);
    }

    /// The runtime, or a structured error explaining why it is unavailable.
    pub fn runtime(&self) -> CommandResult<&Runtime> {
        self.runtime.as_ref().map_err(|reason| CommandError {
            code: ErrorCode::Storage,
            message: format!("The local database is unavailable: {reason}"),
        })
    }

    /// Stop capture before the process exits. Safe to call repeatedly.
    pub fn shutdown(&self) {
        #[cfg(windows)]
        self.stop_browser_pipe();
        if let Ok(rt) = &self.runtime {
            rt.shutdown();
        }
    }
}

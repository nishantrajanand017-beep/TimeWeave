//! Local AI commands (Ollama on this computer only).
//!
//! These can wait seconds to minutes for the model, so each runs on a
//! blocking worker thread: the window and recording stay responsive.

use dtm_core::error::{CoreError, CoreResult};
use dtm_runtime::{
    AiSettings, AiStatus, GroundedReply, HybridQuery, HybridResult, MemoryRequest, Runtime,
    SummaryRequest,
};
use tauri::{AppHandle, Manager};

use crate::error::CommandResult;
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
    .map_err(|e| CoreError::Internal(format!("AI task failed: {e}")))?
}

#[tauri::command]
pub async fn get_ai_status(app: AppHandle) -> CommandResult<AiStatus> {
    blocking(app, |rt| Ok(rt.ai_status())).await
}

#[tauri::command]
pub async fn set_ai_settings(app: AppHandle, settings: AiSettings) -> CommandResult<AiStatus> {
    blocking(app, move |rt| rt.set_ai_settings(&settings)).await
}

#[tauri::command]
pub async fn rebuild_ai_index(app: AppHandle) -> CommandResult<AiStatus> {
    blocking(app, Runtime::rebuild_ai_index).await
}

#[tauri::command]
pub async fn search_hybrid(app: AppHandle, query: HybridQuery) -> CommandResult<HybridResult> {
    blocking(app, move |rt| rt.hybrid_search(&query)).await
}

#[tauri::command]
pub async fn summarize_activity(
    app: AppHandle,
    request: SummaryRequest,
) -> CommandResult<GroundedReply> {
    blocking(app, move |rt| rt.summarize(&request)).await
}

#[tauri::command]
pub async fn ask_memory(app: AppHandle, request: MemoryRequest) -> CommandResult<GroundedReply> {
    blocking(app, move |rt| rt.ask_memory(&request)).await
}

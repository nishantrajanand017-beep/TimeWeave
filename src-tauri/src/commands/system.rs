use dtm_core::event::CaptureState;
use dtm_core::status::{Availability, SubsystemStatus};
use dtm_runtime::DatabaseInfo;
use serde::Serialize;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

/// Static information about the running build.
#[derive(Debug, Serialize)]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub platform: &'static str,
    pub event_schema_version: u16,
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        name: "Digital Time Machine",
        version: env!("CARGO_PKG_VERSION"),
        platform: state.platform.os().name(),
        event_schema_version: dtm_core::EVENT_SCHEMA_VERSION,
    }
}

#[tauri::command]
pub fn get_database_info(state: State<'_, AppState>) -> CommandResult<DatabaseInfo> {
    Ok(state.runtime()?.database_info()?)
}

/// Real status of each subsystem (nothing here is hard-coded "ready" unless
/// it actually is).
#[tauri::command]
pub fn get_subsystem_status(state: State<'_, AppState>) -> Vec<SubsystemStatus> {
    let mut out = vec![SubsystemStatus {
        id: "privacy",
        label: "Privacy controls",
        availability: Availability::Ready,
        detail: "Permanent rules enforced".into(),
    }];
    match state.runtime() {
        Ok(rt) => {
            let capture = rt.capture_status();
            out.push(SubsystemStatus {
                id: "capture",
                label: "Activity capture",
                availability: if capture.state == CaptureState::Running {
                    Availability::Ready
                } else {
                    Availability::Disabled
                },
                detail: match capture.state {
                    CaptureState::Running => "Recording".into(),
                    CaptureState::Paused => "Paused".into(),
                    CaptureState::Stopped => "Stopped".into(),
                },
            });
            let db = rt.database_info();
            out.push(SubsystemStatus {
                id: "storage",
                label: "Local database",
                availability: if db.is_ok() {
                    Availability::Ready
                } else {
                    Availability::Unsupported
                },
                detail: match db {
                    Ok(info) if info.fts5 => {
                        format!("Schema v{}, full-text index ready", info.schema_version)
                    }
                    Ok(info) => format!(
                        "Schema v{}, full-text index unavailable",
                        info.schema_version
                    ),
                    Err(e) => e.to_string(),
                },
            });
        }
        Err(e) => out.push(SubsystemStatus {
            id: "storage",
            label: "Local database",
            availability: Availability::Unsupported,
            detail: e.message,
        }),
    }
    out.extend([
        SubsystemStatus::not_implemented("search", "Search", "Phase 2"),
        SubsystemStatus::not_implemented("ai", "Local AI (Ollama)", "Phase 3"),
        SubsystemStatus::not_implemented("screenshots", "Screenshots", "Phase 2"),
    ]);
    out
}

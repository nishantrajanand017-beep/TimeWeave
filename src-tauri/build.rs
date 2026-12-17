//! Registers the application's IPC commands with Tauri's permission system.
//!
//! Every command listed here gets an auto-generated `allow-<command>`
//! permission. A command is callable from the frontend only if that
//! permission is granted in `capabilities/*.json`. Commands *not* listed here
//! cannot be invoked at all.

const COMMANDS: &[&str] = &[
    "get_app_info",
    "get_subsystem_status",
    "get_database_info",
    "get_privacy_rules",
    "list_privacy_rules",
    "approve_folder",
    "exclude_folder",
    "set_folder_enabled",
    "add_exclusion",
    "remove_privacy_rule",
    "get_capture_status",
    "start_capture",
    "pause_capture",
    "resume_capture",
    "stop_capture",
    "get_capture_settings",
    "update_capture_settings",
    "get_recent_activities",
    "get_activities",
    "get_applications",
    "get_file_events",
    "list_projects",
    "register_project",
    "remove_project",
    "get_git_events",
    "delete_activity_range",
    "delete_all_activity",
    "query_activities",
    "get_activity_buckets",
    "get_sessions",
    "get_activity_detail",
    "get_browser_events",
    "get_analytics",
    "get_knowledge_graph",
    "take_screenshot",
    "list_screenshots",
    "get_screenshot_image",
    "delete_screenshot",
    "get_browser_status",
    "set_browser_integration",
    "set_browser_paused",
    "search_activity",
    "get_ai_status",
    "set_ai_settings",
    "rebuild_ai_index",
    "search_hybrid",
    "summarize_activity",
    "ask_memory",
    "get_retention_status",
    "preview_retention",
    "set_retention",
    "check_database",
    "backup_database",
    "open_folder",
];

// A build script has no caller to report to; failing loudly is correct.
#[allow(clippy::expect_used)]
fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}

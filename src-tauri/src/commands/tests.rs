//! IPC boundary tests.
//!
//! Argument validation itself is covered in `dtm-runtime`; these tests check
//! the shell: every registered command is granted exactly once, nothing else
//! (in particular no filesystem or dialog plugin permission) is granted to
//! the `WebView`, and a missing database yields a structured `storage` error.

use std::sync::Arc;

use dtm_core::ErrorCode;

use crate::state::AppState;

const BUILD_RS: &str = include_str!("../../build.rs");
const CAPABILITY: &str = include_str!("../../capabilities/default.json");
const LIB_RS: &str = include_str!("../lib.rs");

fn registered_commands() -> Vec<String> {
    let start = BUILD_RS.find("const COMMANDS").unwrap();
    let end = start + BUILD_RS[start..].find("];").unwrap();
    BUILD_RS[start..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_command_is_registered_handled_and_granted() {
    let cap: serde_json::Value = serde_json::from_str(CAPABILITY).unwrap();
    let granted: Vec<&str> = cap["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    let commands = registered_commands();
    assert!(commands.len() >= 20);
    for c in &commands {
        let perm = format!("allow-{}", c.replace('_', "-"));
        assert!(granted.contains(&perm.as_str()), "{perm} not granted");
        assert!(
            LIB_RS.contains(&format!("::{c},")),
            "{c} not in generate_handler!"
        );
    }
    for p in &granted {
        assert!(
            *p == "core:default" || p.starts_with("allow-"),
            "unexpected permission {p}: plugin permissions (fs, dialog, shell) must not be granted"
        );
    }
    assert_eq!(granted.len(), commands.len() + 1);
}

#[test]
fn unavailable_database_is_a_structured_error() {
    let state = AppState::new(dtm_platform::current(), Err("disk unavailable".into()));
    let err = state.runtime().unwrap_err();
    assert_eq!(err.code, ErrorCode::Storage);
    assert!(err.message.contains("disk unavailable"));
    state.shutdown(); // must not panic
}

#[test]
fn runtime_errors_keep_their_code() {
    let dir = tempfile::tempdir().unwrap();
    let rt = dtm_runtime::Runtime::new(dir.path(), dtm_platform::current()).unwrap();
    let state = AppState::new(Arc::clone(&dtm_platform::current()), Ok(rt));
    let err = crate::error::CommandError::from(
        state.runtime().unwrap().recent_activities(0).unwrap_err(),
    );
    assert_eq!(err.code, ErrorCode::InvalidInput);
    let err =
        crate::error::CommandError::from(state.runtime().unwrap().pause_capture().unwrap_err());
    assert_eq!(err.code, ErrorCode::InvalidInput);
    state.shutdown();
}

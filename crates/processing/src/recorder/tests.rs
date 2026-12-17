//! Recorder tests against an in-memory database. All data is synthetic.

use dtm_core::event::FileChangeKind;

use super::*;

const MIN: i64 = 60_000;

fn recorder() -> (Recorder, SharedDb) {
    let db = Arc::new(Mutex::new(Database::open_in_memory().unwrap()));
    let r = Recorder::new(db.clone(), Duration::from_mins(10)).unwrap();
    (r, db)
}

fn send(r: &Recorder, at: i64, payload: EventPayload) {
    r.accept(ActivityEvent::now_with(Timestamp(at), payload))
        .unwrap();
}

fn focus(app: &str, title: &str) -> EventPayload {
    EventPayload::AppFocused {
        app_id: app.into(),
        app_name: format!("{app} name"),
        exe_path: Some(format!("C:/example/{app}")),
        title: title.into(),
    }
}

fn state(s: CaptureState) -> EventPayload {
    EventPayload::CaptureStateChanged { state: s }
}

fn all(db: &SharedDb) -> Vec<dtm_core::records::ActivityRecord> {
    db.lock()
        .unwrap()
        .activities_in_range(Timestamp(0), Timestamp(i64::MAX), None, None, 1000)
        .unwrap()
}

#[test]
fn switches_close_previous_activity() {
    let (r, db) = recorder();
    send(&r, 0, state(CaptureState::Running));
    send(&r, 1_000, focus("a.exe", "Doc A"));
    send(&r, 5_000, focus("b.exe", "Doc B"));
    send(
        &r,
        9_000,
        EventPayload::WindowTitleChanged {
            app_id: "b.exe".into(),
            title: "Doc B2".into(),
        },
    );
    let rows = all(&db);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        (rows[0].started_at, rows[0].ended_at),
        (Timestamp(1_000), Some(Timestamp(5_000)))
    );
    assert_eq!(rows[0].end_reason.as_deref(), Some("switched"));
    assert_eq!(
        rows[2].app_name, "b.exe name",
        "title change keeps app info"
    );
    assert_eq!(rows[2].ended_at, None);
    assert!(rows.iter().all(|a| a.session_id == rows[0].session_id));
}

#[test]
fn idle_gap_splits_sessions() {
    let (r, db) = recorder();
    send(&r, 0, focus("a.exe", "A"));
    send(&r, 5 * MIN, EventPayload::IdleStateChanged { idle: true });
    send(&r, 40 * MIN, EventPayload::IdleStateChanged { idle: false });
    send(&r, 40 * MIN, focus("a.exe", "A"));
    let rows = all(&db);
    assert_eq!(rows[0].ended_at, Some(Timestamp(5 * MIN)));
    assert_eq!(rows[0].end_reason.as_deref(), Some("idle"));
    assert_ne!(rows[0].session_id, rows[1].session_id);
    let sessions = db
        .lock()
        .unwrap()
        .sessions_in_range(Timestamp(0), Timestamp(i64::MAX))
        .unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].ended_at, Some(Timestamp(5 * MIN)));
    assert_eq!(sessions[0].end_reason.as_deref(), Some("inactive"));
}

#[test]
fn long_focus_on_one_window_does_not_split_session() {
    let (r, db) = recorder();
    send(&r, 0, focus("a.exe", "A"));
    send(&r, 60 * MIN, focus("b.exe", "B")); // an hour in one window, then switch
    let rows = all(&db);
    assert_eq!(rows[0].session_id, rows[1].session_id);
}

#[test]
fn pause_and_stop_close_activity_and_session() {
    let (r, db) = recorder();
    send(&r, 0, state(CaptureState::Running));
    send(&r, 1_000, focus("a.exe", "A"));
    send(&r, 2_000, state(CaptureState::Paused));
    assert_eq!(r.current_activity(), None);
    let rows = all(&db);
    assert_eq!(rows[0].end_reason.as_deref(), Some("paused"));
    send(&r, 3_000, state(CaptureState::Running));
    send(&r, 3_000, focus("a.exe", "A"));
    send(&r, 4_000, state(CaptureState::Stopped));
    let rows = all(&db);
    assert_eq!(rows[1].end_reason.as_deref(), Some("stopped"));
    assert_ne!(
        rows[0].session_id, rows[1].session_id,
        "pause ends the session"
    );
    let sessions = db
        .lock()
        .unwrap()
        .sessions_in_range(Timestamp(0), Timestamp(i64::MAX))
        .unwrap();
    assert!(sessions.iter().all(|s| s.ended_at.is_some()));
}

#[test]
fn suppression_ends_activity_without_recording() {
    let (r, db) = recorder();
    send(&r, 0, focus("a.exe", "A"));
    r.suppressed(Timestamp(2_000)).unwrap();
    let rows = all(&db);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].ended_at, Some(Timestamp(2_000)));
    assert_eq!(rows[0].end_reason.as_deref(), Some("excluded"));
}

#[test]
fn duplicate_focus_events_are_not_stored_twice() {
    let (r, db) = recorder();
    send(&r, 1_000, focus("a.exe", "A"));
    // Identical replay (same app, time and title).
    send(&r, 1_000, focus("a.exe", "A"));
    assert_eq!(all(&db).len(), 1);
}

#[test]
fn project_association_for_activities_files_and_git() {
    let (r, db) = recorder();
    let p = db
        .lock()
        .unwrap()
        .insert_project(
            "Example Proj",
            "C:/example/example-proj",
            Some("C:/example/example-proj"),
            Timestamp(0),
        )
        .unwrap();
    r.reload_projects(std::slice::from_ref(&p));
    send(
        &r,
        0,
        focus("editor.exe", "main.rs - example-proj - Editor"),
    );
    send(
        &r,
        1_000,
        EventPayload::FileChanged {
            path: "C:\\example\\example-proj\\src\\main.rs".into(),
            change: FileChangeKind::Modified,
            previous_path: None,
        },
    );
    send(
        &r,
        2_000,
        EventPayload::GitCommit {
            repository: "C:\\example\\example-proj".into(),
            branch: Some("main".into()),
            commit: "abcdef1".into(),
            committed_at: Timestamp(1_500),
            summary: "Example change".into(),
        },
    );
    send(
        &r,
        2_500,
        EventPayload::GitCommit {
            repository: "C:\\example\\unregistered".into(),
            branch: None,
            commit: "abcdef2".into(),
            committed_at: Timestamp(1_500),
            summary: "Ignored".into(),
        },
    );
    let db = db.lock().unwrap();
    let acts = db
        .activities_in_range(Timestamp(0), Timestamp(10_000), None, Some(p.id), 10)
        .unwrap();
    assert_eq!(acts.len(), 1);
    let files = db
        .file_events_in_range(Timestamp(0), Timestamp(10_000), Some(p.id), 10)
        .unwrap();
    assert_eq!(files.len(), 1);
    let git = db.git_events(None, 10).unwrap();
    assert_eq!(git.len(), 1, "commits of unregistered repos are ignored");
    assert_eq!(git[0].project_id, p.id);
}

#[test]
fn app_lifecycle_events_are_recorded() {
    let (r, db) = recorder();
    send(
        &r,
        0,
        EventPayload::AppStarted {
            app_id: "a.exe".into(),
            app_name: "A".into(),
        },
    );
    send(
        &r,
        10,
        EventPayload::AppClosed {
            app_id: "a.exe".into(),
        },
    );
    assert_eq!(db.lock().unwrap().app_event_count().unwrap(), 2);
}

#[test]
fn heartbeat_is_throttled_and_used_for_crash_recovery() {
    let db = Arc::new(Mutex::new(Database::open_in_memory().unwrap()));
    {
        let r = Recorder::new(db.clone(), Duration::from_secs(600)).unwrap();
        send(&r, 100_000, focus("a.exe", "A"));
        r.heartbeat(Timestamp(110_000)).unwrap();
        r.heartbeat(Timestamp(120_000)).unwrap(); // throttled (<30 s since last write)
        r.heartbeat(Timestamp(150_000)).unwrap();
        // Simulated crash: the recorder is dropped without a Stopped event.
    }
    let _restarted = Recorder::new(db.clone(), Duration::from_secs(600)).unwrap();
    let rows = all(&db);
    assert_eq!(rows[0].ended_at, Some(Timestamp(150_000)));
    assert_eq!(rows[0].end_reason.as_deref(), Some("interrupted"));
}

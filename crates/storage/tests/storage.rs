//! Storage integration tests. All data here is synthetic test data.
#![allow(
    clippy::expect_used,
    reason = "shared test helpers: a failed setup must abort the test"
)]

use dtm_core::event::FileChangeKind;
use dtm_core::records::RuleKind;
use dtm_core::time::Timestamp;
use dtm_storage::{
    ActivityStart, AppEventKind, DATABASE_FILE_NAME, Database, LATEST_VERSION, NewFileEvent,
    NewGitEvent,
};

fn mem() -> Database {
    Database::open_in_memory().expect("in-memory database")
}

fn start(session: i64, title: &str, at: i64) -> ActivityStart<'_> {
    ActivityStart {
        app_id: "example.exe",
        app_name: "Example",
        exe_path: Some("C:/example/example.exe"),
        title,
        started_at: Timestamp(at),
        session_id: session,
        project_id: None,
    }
}

#[test]
fn initializes_all_tables_and_version() {
    let db = mem();
    assert_eq!(db.schema_version().unwrap(), LATEST_VERSION);
    assert!(db.foreign_keys_enabled().unwrap());
    let tables = db.table_names().unwrap();
    for t in [
        "applications",
        "projects",
        "sessions",
        "activities",
        "screenshots",
        "file_events",
        "browser_events",
        "git_events",
        "activity_fts",
        "embeddings",
        "privacy_rules",
        "settings",
        "app_events",
    ] {
        assert!(
            tables.contains(&t.to_string()),
            "missing table {t}: {tables:?}"
        );
    }
}

#[test]
fn fts5_is_verified_and_usable() {
    let db = mem();
    assert!(dtm_storage::fts5_compiled_in_for_tests(&db));
    assert!(db.fts5_enabled());
    let s = db.start_session(Timestamp(0)).unwrap();
    let id = db
        .start_activity(&start(s, "Quarterly planning notes", 10))
        .unwrap()
        .unwrap();
    assert_eq!(db.fts_match("activity", "quarterly", 10).unwrap(), vec![id]);
    assert!(
        db.fts_match("activity", "nonexistentword", 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn migrations_are_idempotent_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DATABASE_FILE_NAME);
    let (db, report) = Database::open(&path).unwrap();
    assert!(report.created);
    let s = db.start_session(Timestamp(1)).unwrap();
    db.start_activity(&start(s, "t", 2)).unwrap();
    drop(db);
    let (db, report) = Database::open(&path).unwrap();
    assert!(!report.created);
    assert_eq!(report.recovered_from, None);
    assert_eq!(db.schema_version().unwrap(), LATEST_VERSION);
    assert_eq!(
        db.recent_activities(10).unwrap().len(),
        1,
        "data survives reopen"
    );
}

#[test]
fn corrupt_file_is_quarantined_not_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DATABASE_FILE_NAME);
    std::fs::write(
        &path,
        b"this is definitely not a sqlite database file, just junk bytes......",
    )
    .unwrap();
    let (db, report) = Database::open(&path).unwrap();
    let backup = report.recovered_from.expect("should report recovery");
    assert!(backup.exists(), "corrupt file must be kept");
    assert_eq!(db.schema_version().unwrap(), LATEST_VERSION);
}

#[test]
fn newer_schema_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DATABASE_FILE_NAME);
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
    }
    let err = Database::open(&path).unwrap_err();
    assert!(err.to_string().contains("newer"));
}

#[test]
fn activity_insert_and_retrieval_by_date_app_project() {
    let db = mem();
    let p = db
        .insert_project("Example", "C:/example/proj", None, Timestamp(0))
        .unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    let a1 = db.start_activity(&start(s, "one", 1_000)).unwrap().unwrap();
    db.end_activity(a1, Timestamp(2_000), "switched").unwrap();
    let mut other = start(s, "two", 2_000);
    other.app_id = "other.exe";
    other.app_name = "Other";
    other.project_id = Some(p.id);
    let a2 = db.start_activity(&other).unwrap().unwrap();

    let all = db
        .activities_in_range(Timestamp(0), Timestamp(10_000), None, None, 100)
        .unwrap();
    assert_eq!(all.iter().map(|a| a.id).collect::<Vec<_>>(), vec![a1, a2]);
    assert_eq!(all[0].ended_at, Some(Timestamp(2_000)));
    assert_eq!(all[1].ended_at, None, "open activity is returned");

    let by_app = db
        .activities_in_range(
            Timestamp(0),
            Timestamp(10_000),
            Some("other.exe"),
            None,
            100,
        )
        .unwrap();
    assert_eq!(by_app.len(), 1);
    assert_eq!(by_app[0].project_name.as_deref(), Some("Example"));

    let by_project = db
        .activities_in_range(Timestamp(0), Timestamp(10_000), None, Some(p.id), 100)
        .unwrap();
    assert_eq!(by_project[0].id, a2);

    let outside = db
        .activities_in_range(Timestamp(3_000_000), Timestamp(4_000_000), None, None, 100)
        .unwrap();
    assert_eq!(outside.len(), 1, "open activity overlaps any later range");
    db.end_activity(a2, Timestamp(3_000), "stopped").unwrap();
    let outside = db
        .activities_in_range(Timestamp(3_000_000), Timestamp(4_000_000), None, None, 100)
        .unwrap();
    assert!(outside.is_empty());

    assert_eq!(db.recent_activities(1).unwrap()[0].id, a2);
    assert_eq!(db.list_applications().unwrap().len(), 2);
}

#[test]
fn duplicate_activities_are_ignored() {
    let db = mem();
    let s = db.start_session(Timestamp(0)).unwrap();
    assert!(db.start_activity(&start(s, "same", 5)).unwrap().is_some());
    assert!(db.start_activity(&start(s, "same", 5)).unwrap().is_none());
    assert_eq!(db.recent_activities(10).unwrap().len(), 1);
}

#[test]
fn foreign_keys_are_enforced() {
    let db = mem();
    // Session 999 does not exist.
    let err = db.start_activity(&start(999, "x", 1)).unwrap_err();
    assert!(
        err.to_string().to_lowercase().contains("foreign key"),
        "{err}"
    );
    let err = db
        .insert_git_event(&NewGitEvent::BranchChanged {
            project_id: 42,
            branch: "main",
            observed_at: Timestamp(0),
        })
        .unwrap_err();
    assert!(err.to_string().to_lowercase().contains("foreign key"));
}

#[test]
fn activities_are_immutable_once_closed() {
    let db = mem();
    let s = db.start_session(Timestamp(0)).unwrap();
    let a = db.start_activity(&start(s, "t", 10)).unwrap().unwrap();
    assert!(db.end_activity(a, Timestamp(20), "switched").unwrap());
    // Closing again is a no-op, not a rewrite.
    assert!(!db.end_activity(a, Timestamp(99), "stopped").unwrap());
    assert_eq!(
        db.get_activity(a).unwrap().unwrap().ended_at,
        Some(Timestamp(20))
    );
    // Direct tampering is rejected by the trigger.
    assert!(
        db.raw_execute_for_tests("UPDATE activities SET title = 'changed'")
            .is_err()
    );
    assert!(
        db.raw_execute_for_tests("UPDATE activities SET ended_at = 50")
            .is_err()
    );
}

#[test]
fn end_is_clamped_to_start() {
    let db = mem();
    let s = db.start_session(Timestamp(100)).unwrap();
    let a = db.start_activity(&start(s, "t", 100)).unwrap().unwrap();
    db.end_activity(a, Timestamp(50), "switched").unwrap();
    assert_eq!(
        db.get_activity(a).unwrap().unwrap().ended_at,
        Some(Timestamp(100))
    );
}

#[test]
fn dangling_rows_close_at_heartbeat() {
    let db = mem();
    let s = db.start_session(Timestamp(1_000)).unwrap();
    let a = db.start_activity(&start(s, "t", 1_000)).unwrap().unwrap();
    db.set_setting_json("capture.heartbeat", &serde_json::json!(5_000))
        .unwrap();
    assert_eq!(db.close_dangling().unwrap(), (1, 1));
    let rec = db.get_activity(a).unwrap().unwrap();
    assert_eq!(rec.ended_at, Some(Timestamp(5_000)));
    assert_eq!(rec.end_reason.as_deref(), Some("interrupted"));
    assert_eq!(db.close_dangling().unwrap(), (0, 0));
}

#[test]
fn file_events_dedupe_and_filter() {
    let db = mem();
    let e = NewFileEvent {
        occurred_at: Timestamp(10),
        path: "C:/example/a.txt",
        previous_path: None,
        change: FileChangeKind::Modified,
        project_id: None,
        session_id: None,
    };
    assert!(db.insert_file_event(&e).unwrap().is_some());
    assert!(
        db.insert_file_event(&e).unwrap().is_none(),
        "exact duplicate ignored"
    );
    let rows = db
        .file_events_in_range(Timestamp(0), Timestamp(100), None, 10)
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].change, "modified");
}

#[test]
fn git_commits_and_branches_dedupe() {
    let db = mem();
    let p = db
        .insert_project(
            "Repo",
            "C:/example/repo",
            Some("C:/example/repo"),
            Timestamp(0),
        )
        .unwrap();
    let commit = NewGitEvent::Commit {
        project_id: p.id,
        branch: Some("main"),
        hash: "abc123",
        committed_at: Timestamp(1_000),
        summary: "Add example",
        observed_at: Timestamp(2_000),
    };
    assert!(db.insert_git_event(&commit).unwrap().is_some());
    assert!(db.insert_git_event(&commit).unwrap().is_none());
    assert!(db.has_commit(p.id, "abc123").unwrap());
    let branch = NewGitEvent::BranchChanged {
        project_id: p.id,
        branch: "main",
        observed_at: Timestamp(3_000),
    };
    assert!(db.insert_git_event(&branch).unwrap().is_some());
    assert!(
        db.insert_git_event(&branch).unwrap().is_none(),
        "same branch again ignored"
    );
    assert_eq!(db.git_events(Some(p.id), 10).unwrap().len(), 2);
    // Deleting the project cascades to its git events.
    assert!(db.delete_project(p.id).unwrap());
    assert!(db.git_events(None, 10).unwrap().is_empty());
}

#[test]
fn project_root_is_unique_case_insensitively() {
    let db = mem();
    db.insert_project("A", "C:\\Example\\Proj", None, Timestamp(0))
        .unwrap();
    assert!(
        db.insert_project("B", "c:/example/proj/", None, Timestamp(0))
            .is_err()
    );
}

#[test]
fn deleting_project_keeps_activities_but_unlinks() {
    let db = mem();
    let p = db
        .insert_project("P", "C:/example/p", None, Timestamp(0))
        .unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    let mut st = start(s, "t", 1);
    st.project_id = Some(p.id);
    let a = db.start_activity(&st).unwrap().unwrap();
    db.end_activity(a, Timestamp(2), "switched").unwrap();
    db.delete_project(p.id).unwrap();
    assert_eq!(db.get_activity(a).unwrap().unwrap().project_id, None);
}

#[test]
fn rules_build_privacy_settings() {
    let db = mem();
    let defaults = db.list_rules(Some(RuleKind::ExcludeApp)).unwrap();
    assert!(
        defaults.iter().any(|r| r.value == "keepass.exe"),
        "password managers excluded by default"
    );
    let w = db
        .insert_rule(RuleKind::WatchFolder, "C:/example/docs", Timestamp(0))
        .unwrap();
    assert!(
        db.insert_rule(RuleKind::WatchFolder, "c:\\example\\docs\\", Timestamp(0))
            .is_err()
    );
    db.insert_rule(RuleKind::ExcludeTitle, "secret", Timestamp(0))
        .unwrap();
    let s = db.privacy_settings().unwrap();
    assert_eq!(s.watched_roots, vec!["C:/example/docs".to_string()]);
    assert_eq!(s.excluded_title_keywords, vec!["secret".to_string()]);
    db.set_rule_enabled(w.id, false).unwrap();
    assert!(
        db.privacy_settings().unwrap().watched_roots.is_empty(),
        "paused folder not applied"
    );
    assert!(db.delete_rule(w.id).unwrap());
    assert!(db.get_rule(w.id).unwrap().is_none());
}

#[test]
fn app_events_dedupe() {
    let db = mem();
    db.record_app_event("example.exe", "Example", AppEventKind::Closed, Timestamp(5))
        .unwrap();
    db.record_app_event("example.exe", "Example", AppEventKind::Closed, Timestamp(5))
        .unwrap();
    assert_eq!(db.app_event_count().unwrap(), 1);
}

#[test]
fn settings_round_trip() {
    let db = mem();
    assert!(db.setting_json("x").unwrap().is_none());
    db.set_setting_json("x", &serde_json::json!({"a": 1}))
        .unwrap();
    db.set_setting_json("x", &serde_json::json!({"a": 2}))
        .unwrap();
    assert_eq!(db.setting_json("x").unwrap().unwrap()["a"], 2);
}

#[test]
fn timestamps_are_stored_as_utc_millis() {
    let db = mem();
    let now = Timestamp::now();
    let s = db.start_session(now).unwrap();
    db.start_activity(&start(s, "t", now.0)).unwrap();
    assert_eq!(db.recent_activities(1).unwrap()[0].started_at, now);
}

/// Two sessions: one at `t=1_000` (two activities), one at `t=100_000` (one), plus
/// file, Git, app and screenshot rows at both times.
fn seeded() -> (Database, i64) {
    let db = mem();
    let p = db
        .insert_project(
            "Repo",
            "C:/example/repo",
            Some("C:/example/repo"),
            Timestamp(0),
        )
        .expect("seed");
    let s1 = db.start_session(Timestamp(1_000)).expect("seed");
    db.start_activity(&start(s1, "Early one", 1_000))
        .expect("seed");
    db.start_activity(&start(s1, "Early two", 2_000))
        .expect("seed");
    let s2 = db.start_session(Timestamp(100_000)).expect("seed");
    db.start_activity(&start(s2, "Late one", 100_000))
        .expect("seed");
    for (at, path) in [
        (1_500, "C:/example/early.txt"),
        (100_500, "C:/example/late.txt"),
    ] {
        db.insert_file_event(&NewFileEvent {
            occurred_at: Timestamp(at),
            path,
            previous_path: None,
            change: FileChangeKind::Created,
            project_id: Some(p.id),
            session_id: None,
        })
        .expect("seed");
    }
    for (at, hash) in [(1_200, "aaa111"), (100_200, "bbb222")] {
        db.insert_git_event(&NewGitEvent::Commit {
            project_id: p.id,
            branch: Some("main"),
            hash,
            committed_at: Timestamp(at),
            summary: "Example commit",
            observed_at: Timestamp(200_000),
        })
        .expect("seed");
    }
    db.record_app_event(
        "example.exe",
        "Example",
        AppEventKind::Closed,
        Timestamp(1_800),
    )
    .expect("seed");
    db.raw_execute_for_tests(
        "INSERT INTO screenshots (captured_at, file_name, width, height) VALUES \
         (1500, 'early.png', 1, 1), (100500, 'late.png', 1, 1)",
    )
    .expect("seed");
    (db, p.id)
}

fn count(db: &Database, table: &str) -> usize {
    db.count_rows_for_tests(table).expect("seed")
}

#[test]
fn delete_range_removes_only_rows_in_range() {
    let (db, project) = seeded();
    let report = db.delete_range(Timestamp(0), Timestamp(50_000)).unwrap();
    assert_eq!(report.activities, 2);
    assert_eq!(report.sessions, 1, "the emptied early session is removed");
    assert_eq!(report.file_events, 1);
    assert_eq!(report.git_events, 1);
    assert_eq!(report.app_events, 1);
    assert_eq!(report.screenshots, 1);
    assert_eq!(report.screenshot_files, ["early.png"]);

    let left = db
        .activities_in_range(Timestamp(0), Timestamp(i64::MAX), None, None, 10)
        .unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].title, "Late one");
    assert_eq!(count(&db, "sessions"), 1);
    assert_eq!(count(&db, "file_events"), 1);
    assert_eq!(count(&db, "screenshots"), 1);
    let git = db.git_events(Some(project), 10).unwrap();
    assert_eq!(git.len(), 1);
    assert_eq!(git[0].commit_hash.as_deref(), Some("bbb222"));
    assert_eq!(count(&db, "applications"), 1, "still referenced");
    assert_eq!(count(&db, "projects"), 1, "configuration kept");
}

#[test]
fn delete_range_keeps_fts_index_consistent() {
    let (db, _) = seeded();
    assert_eq!(db.fts_match("activity", "Early", 10).unwrap().len(), 2);
    assert_eq!(db.fts_match("file", "early", 10).unwrap().len(), 1);
    db.delete_range(Timestamp(0), Timestamp(50_000)).unwrap();
    assert!(db.fts_match("activity", "Early", 10).unwrap().is_empty());
    assert!(db.fts_match("file", "early", 10).unwrap().is_empty());
    assert_eq!(db.fts_match("activity", "Late", 10).unwrap().len(), 1);
    assert_eq!(db.fts_match("git", "Example", 10).unwrap().len(), 1);
}

#[test]
fn delete_range_keeps_sessions_that_still_have_activity() {
    let (db, _) = seeded();
    // Deletes only "Early two"; its session still holds "Early one".
    let report = db.delete_range(Timestamp(2_000), Timestamp(3_000)).unwrap();
    assert_eq!(report.activities, 1);
    assert_eq!(report.sessions, 0);
    assert_eq!(count(&db, "sessions"), 2);
}

#[test]
fn delete_range_rejects_empty_range() {
    let db = mem();
    assert!(db.delete_range(Timestamp(5), Timestamp(5)).is_err());
}

#[test]
fn delete_all_clears_activity_but_keeps_configuration() {
    let (db, _) = seeded();
    db.set_setting_json("capture.heartbeat", &serde_json::json!(1))
        .unwrap();
    db.set_setting_json("capture.settings", &serde_json::json!({"x": 1}))
        .unwrap();
    let rules_before = db.list_rules(None).unwrap().len();
    let report = db.delete_all_activity().unwrap();
    assert_eq!(report.activities, 3);
    assert_eq!(report.screenshot_files.len(), 2);
    for t in [
        "activities",
        "sessions",
        "app_events",
        "applications",
        "file_events",
        "git_events",
        "browser_events",
        "screenshots",
        "embeddings",
    ] {
        assert_eq!(count(&db, t), 0, "{t} not empty");
    }
    assert_eq!(count(&db, "activity_fts"), 0);
    assert_eq!(count(&db, "projects"), 1);
    assert_eq!(db.list_rules(None).unwrap().len(), rules_before);
    assert!(db.setting_json("capture.heartbeat").unwrap().is_none());
    assert!(db.setting_json("capture.settings").unwrap().is_some());
}

#[test]
fn deletion_purges_the_wal_of_a_file_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DATABASE_FILE_NAME);
    let (db, _) = Database::open(&path).unwrap();
    let s = db.start_session(Timestamp(1)).unwrap();
    db.start_activity(&start(s, "Sensitive title", 1)).unwrap();
    db.delete_all_activity().unwrap();
    let wal = dir.path().join(format!("{DATABASE_FILE_NAME}-wal"));
    let wal_len = std::fs::metadata(&wal).map_or(0, |m| m.len());
    assert_eq!(wal_len, 0, "WAL truncated after deletion");
    drop(db);
    let bytes = std::fs::read(&path).unwrap();
    let needle = b"Sensitive title";
    assert!(
        !bytes.windows(needle.len()).any(|w| w == needle),
        "deleted text still present in the database file"
    );
}

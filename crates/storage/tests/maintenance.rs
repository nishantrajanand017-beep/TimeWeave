//! Backup, integrity check and retention counts.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use dtm_core::time::Timestamp;
use dtm_storage::{ActivityFilter, ActivityStart, Database, SortOrder};

const DAY: i64 = 86_400_000;

fn activity(db: &Database, session: i64, title: &str, start: i64) {
    let id = db
        .start_activity(&ActivityStart {
            app_id: "editor.exe",
            app_name: "Editor",
            exe_path: None,
            title,
            started_at: Timestamp(start),
            session_id: session,
            project_id: None,
        })
        .unwrap()
        .unwrap();
    db.end_activity(id, Timestamp(start + 60_000), "switched")
        .unwrap();
}

fn count(db: &Database) -> usize {
    db.query_activities(
        &ActivityFilter::default(),
        SortOrder::NewestFirst,
        None,
        1000,
    )
    .unwrap()
    .items
    .len()
}

#[test]
fn backup_is_a_complete_readable_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _) = Database::open(&dir.path().join("live.sqlite3")).unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    for i in 0..5 {
        activity(&db, s, &format!("Doc {i}"), i * DAY);
    }
    let dest = dir.path().join("copy.sqlite3");
    let bytes = db.backup_to(&dest).unwrap();
    assert!(bytes > 0);
    // Existing files are never overwritten.
    assert!(db.backup_to(&dest).is_err());

    let (copy, report) = Database::open(&dest).unwrap();
    assert!(report.recovered_from.is_none());
    assert_eq!(count(&copy), 5);
    assert_eq!(copy.schema_version().unwrap(), db.schema_version().unwrap());
    assert!(copy.integrity_report().unwrap().ok);
}

#[test]
fn integrity_report_is_ok_for_a_healthy_database() {
    let db = Database::open_in_memory().unwrap();
    let r = db.integrity_report().unwrap();
    assert!(r.ok, "{r:?}");
    assert!(r.problems.is_empty());
    assert_eq!(r.foreign_key_violations, 0);
}

#[test]
fn retention_preview_counts_rows_before_the_cutoff() {
    let db = Database::open_in_memory().unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    for i in 0..10 {
        activity(&db, s, "Doc", i * DAY);
    }
    let p = db.retention_preview(Timestamp(4 * DAY)).unwrap();
    assert_eq!(p.activities, 4);
    assert_eq!(p.oldest, Some(0));
    let none = db.retention_preview(Timestamp(0)).unwrap();
    assert_eq!(none.activities, 0);
}

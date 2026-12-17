//! Retention, backup and integrity checks through the runtime.

use super::*;

const DAY: i64 = 86_400_000;

#[test]
fn retention_is_off_by_default_validated_and_deletes_only_old_activity() {
    let env = Env::new();
    let rt = env.runtime();
    let rows = record_three_windows(&env, &rt);
    rt.stop_capture().unwrap();
    let now = rows[2].started_at.0;

    // Off by default: nothing happens, even far in the future.
    let status = rt.retention_status().unwrap();
    assert!(!status.settings.enabled);
    assert!(
        rt.run_retention_for_tests(Timestamp(now + 1000 * DAY))
            .is_none()
    );
    assert_eq!(rt.recent_activities(10).unwrap().len(), 3);

    // Out-of-range periods are refused.
    for keep_days in [0, MIN_KEEP_DAYS - 1, MAX_KEEP_DAYS + 1] {
        assert_eq!(
            code(rt.set_retention(RetentionSettings {
                enabled: true,
                keep_days
            })),
            ErrorCode::InvalidInput
        );
        assert_eq!(
            code(rt.preview_retention(keep_days)),
            ErrorCode::InvalidInput
        );
    }

    // Turning it on runs at once; recent activity is kept.
    let status = rt
        .set_retention(RetentionSettings {
            enabled: true,
            keep_days: 30,
        })
        .unwrap();
    assert!(status.settings.enabled);
    assert_eq!(status.last_run.as_ref().map(|r| r.activities), Some(0));
    assert_eq!(rt.recent_activities(10).unwrap().len(), 3);
    assert_eq!(status.preview.activities, 0);

    // 31 days later everything recorded here is older than 30 days.
    let run = rt
        .run_retention_for_tests(Timestamp(now + 31 * DAY))
        .unwrap();
    assert_eq!(run.activities, 3);
    assert!(rt.recent_activities(10).unwrap().is_empty());
    let status = rt.retention_status().unwrap();
    assert_eq!(status.last_run.unwrap().activities, 3);

    // Settings persist across restarts.
    drop(rt);
    let rt = env.runtime();
    assert_eq!(
        rt.retention_status().unwrap().settings,
        RetentionSettings {
            enabled: true,
            keep_days: 30
        }
    );
    rt.set_retention(RetentionSettings {
        enabled: false,
        keep_days: 30,
    })
    .unwrap();
    assert!(
        rt.run_retention_for_tests(Timestamp(now + 400 * DAY))
            .is_none()
    );
}

#[test]
fn backup_copies_the_database_and_refuses_the_live_file() {
    let env = Env::new();
    let rt = env.runtime();
    record_three_windows(&env, &rt);
    rt.stop_capture().unwrap();

    let dest = env.work.path().join("backup.sqlite3");
    let report = rt.backup_database(&dest).unwrap();
    assert!(report.bytes > 0);
    assert!(dest.exists());
    assert!(!dest.with_extension("partial").exists());
    let (copy, _) = Database::open(&dest).unwrap();
    assert_eq!(copy.recent_activities(10).unwrap().len(), 3);
    drop(copy);

    // Choosing the same file again replaces it (the save dialog asked).
    rt.backup_database(&dest).unwrap();

    let live = env.data.path().join(DATABASE_FILE_NAME);
    assert_eq!(code(rt.backup_database(&live)), ErrorCode::InvalidInput);
    let wal = env.data.path().join(format!("{DATABASE_FILE_NAME}-wal"));
    assert_eq!(code(rt.backup_database(&wal)), ErrorCode::InvalidInput);

    let check = rt.check_database().unwrap();
    assert!(check.ok, "{check:?}");
}

#[test]
fn the_log_records_events_without_recorded_text() {
    let env = Env::new();
    dtm_core::diag::init(env.data.path()).unwrap();
    let rt = env.runtime();
    record_three_windows(&env, &rt);
    rt.stop_capture().unwrap();
    rt.delete_all_activity(DELETE_ALL_CONFIRMATION).unwrap();
    rt.shutdown();
    let log = std::fs::read_to_string(env.data.path().join("logs").join("dtm.log")).unwrap();
    assert!(log.contains("capture: started"), "{log}");
    assert!(
        log.contains("deletion: all activity deleted activities=3"),
        "{log}"
    );
    assert!(log.contains("runtime: shut down"), "{log}");
    for title in [
        "Quarterly report",
        "Docs page",
        "Budget notes",
        "editor.exe",
    ] {
        assert!(!log.contains(title), "{title} leaked into the log");
    }
}

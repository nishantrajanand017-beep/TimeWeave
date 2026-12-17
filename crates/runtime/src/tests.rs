//! Runtime tests: command validation, folder rules, settings, lifecycle and
//! persistence across restarts. Window data comes from a scripted adapter;
//! nothing here is real user activity.

use std::process::Command;
use std::time::Instant;

use dtm_core::ErrorCode;
use dtm_core::event::CaptureState;
use dtm_platform::{ForegroundWindow, OsFamily, ProcessWatch, RawImage};

use super::*;

#[derive(Debug, Default)]
struct FakeAdapter {
    window: Mutex<Option<ForegroundWindow>>,
    /// Other windows visible on screen (behind the foreground one).
    others: Mutex<Vec<ForegroundWindow>>,
    /// Image returned by `capture_screen`; `None` simulates a capture failure.
    screen: Mutex<Option<RawImage>>,
}

impl FakeAdapter {
    fn show(&self, pid: u32, app: &str, title: &str) {
        *self.window.lock().unwrap() = Some(ForegroundWindow {
            pid,
            app_id: app.into(),
            app_name: format!("{app} (fixture)"),
            exe_path: None,
            title: title.into(),
            process_started_at: None,
        });
    }
}

impl PlatformAdapter for FakeAdapter {
    fn os(&self) -> OsFamily {
        OsFamily::current()
    }
    fn foreground_window(&self) -> CoreResult<Option<ForegroundWindow>> {
        Ok(self.window.lock().unwrap().clone())
    }
    fn visible_windows(&self) -> CoreResult<Vec<ForegroundWindow>> {
        let mut all: Vec<ForegroundWindow> = self.window.lock().unwrap().iter().cloned().collect();
        all.extend(self.others.lock().unwrap().iter().cloned());
        Ok(all)
    }
    fn idle_duration(&self) -> CoreResult<Duration> {
        Ok(Duration::ZERO)
    }
    fn watch_process(&self, _pid: u32) -> Option<Box<dyn ProcessWatch>> {
        None
    }
    fn capture_screen(&self, _point: Option<(i32, i32)>) -> CoreResult<RawImage> {
        self.screen
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| CoreError::Internal("screen capture failed (fixture)".into()))
    }
}

struct Env {
    data: tempfile::TempDir,
    work: tempfile::TempDir,
    adapter: Arc<FakeAdapter>,
}

impl Env {
    fn new() -> Self {
        Self {
            data: tempfile::tempdir().unwrap(),
            work: tempfile::tempdir().unwrap(),
            adapter: Arc::new(FakeAdapter::default()),
        }
    }
    fn runtime(&self) -> Runtime {
        let rt = Runtime::new(self.data.path(), self.adapter.clone()).unwrap();
        // Fast polling for tests.
        rt.update_capture_settings(CaptureSettings {
            poll_interval_ms: 250,
            idle_threshold_secs: 300,
            session_gap_minutes: 10,
        })
        .unwrap();
        rt
    }
    fn dir(&self, name: &str) -> PathBuf {
        let p = self.work.path().join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
}

fn code<T: std::fmt::Debug>(r: CoreResult<T>) -> ErrorCode {
    r.unwrap_err().code()
}

fn wait_for(mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    false
}

#[test]
fn query_commands_validate_input() {
    let env = Env::new();
    let rt = env.runtime();
    assert_eq!(code(rt.recent_activities(0)), ErrorCode::InvalidInput);
    assert_eq!(
        code(rt.recent_activities(MAX_LIMIT + 1)),
        ErrorCode::InvalidInput
    );
    assert!(
        rt.recent_activities(10).unwrap().is_empty(),
        "fresh database is empty"
    );
    assert_eq!(
        code(rt.activities_in_range(10, 5, None, None, 10)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.activities_in_range(0, MAX_RANGE_MS + 1, None, None, 10)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.activities_in_range(0, 10, Some("bad\u{0}app"), None, 10)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.activities_in_range(0, 10, None, Some(0), 10)),
        ErrorCode::InvalidInput
    );
    assert!(rt.activities_in_range(0, 10, Some(""), None, 10).is_ok());
    assert_eq!(
        code(rt.file_events(0, 10, Some(-1), 10)),
        ErrorCode::InvalidInput
    );
    assert_eq!(code(rt.git_events(None, 0)), ErrorCode::InvalidInput);
    assert_eq!(code(rt.remove_rule(0)), ErrorCode::InvalidInput);
    assert_eq!(code(rt.remove_rule(999_999)), ErrorCode::InvalidInput);
    assert_eq!(code(rt.remove_project(999_999)), ErrorCode::InvalidInput);
}

#[test]
fn exclusion_rules_are_validated() {
    let env = Env::new();
    let rt = env.runtime();
    assert_eq!(
        code(rt.add_exclusion("watch_folder", "x")),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.add_exclusion("nonsense", "x")),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.add_exclusion("exclude_app", "  ")),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.add_exclusion("exclude_app", "C:\\x\\app.exe")),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.add_exclusion("exclude_title", "a")),
        ErrorCode::InvalidInput
    );
    let r = rt.add_exclusion("exclude_app", "Example.EXE").unwrap();
    assert_eq!(r.value, "example.exe");
    assert_eq!(
        code(rt.add_exclusion("exclude_app", "example.exe")),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.set_folder_enabled(r.id, false)),
        ErrorCode::InvalidInput
    );
    rt.remove_rule(r.id).unwrap();
}

#[test]
fn folder_approval_rules() {
    let env = Env::new();
    let rt = env.runtime();
    let docs = env.dir("docs");
    let file = docs.join("file.txt");
    std::fs::write(&file, b"x").unwrap();

    assert_eq!(
        code(rt.approve_folder(Path::new("relative/dir"))),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.approve_folder(&env.work.path().join("missing"))),
        ErrorCode::InvalidInput
    );
    assert_eq!(code(rt.approve_folder(&file)), ErrorCode::InvalidInput);
    #[cfg(windows)]
    assert_eq!(
        code(rt.approve_folder(Path::new("C:\\"))),
        ErrorCode::InvalidInput
    );
    if let Some(home) = std::env::var_os("USERPROFILE") {
        assert_eq!(
            code(rt.approve_folder(Path::new(&home))),
            ErrorCode::InvalidInput
        );
    }
    if let Some(sys) = std::env::var_os("SystemRoot") {
        assert_eq!(
            code(rt.approve_folder(Path::new(&sys))),
            ErrorCode::InvalidInput
        );
    }
    assert_eq!(
        code(rt.approve_folder(env.data.path())),
        ErrorCode::InvalidInput
    );

    let rule = rt.approve_folder(&docs).unwrap();
    assert_eq!(
        code(rt.approve_folder(&env.dir("docs/sub"))),
        ErrorCode::InvalidInput,
        "overlap"
    );
    assert_eq!(
        code(rt.approve_folder(&docs)),
        ErrorCode::InvalidInput,
        "duplicate"
    );

    assert_eq!(
        code(rt.exclude_folder(&env.dir("elsewhere"))),
        ErrorCode::InvalidInput,
        "exclusion must be inside an approved folder"
    );
    let ex = rt.exclude_folder(&env.dir("docs/private")).unwrap();
    assert_eq!(ex.kind, RuleKind::ExcludeFolder);

    let paused = rt.set_folder_enabled(rule.id, false).unwrap();
    assert!(!paused.enabled);
    rt.remove_rule(rule.id).unwrap();
    assert!(rt.rules().unwrap().iter().all(|r| r.id != rule.id));
}

#[test]
fn settings_are_validated_and_persisted() {
    let env = Env::new();
    {
        let rt = env.runtime();
        let bad = CaptureSettings {
            poll_interval_ms: 10,
            ..CaptureSettings::default()
        };
        assert_eq!(
            code(rt.update_capture_settings(bad)),
            ErrorCode::InvalidInput
        );
        let bad = CaptureSettings {
            idle_threshold_secs: 3_600,
            session_gap_minutes: 5,
            ..CaptureSettings::default()
        };
        assert_eq!(
            code(rt.update_capture_settings(bad)),
            ErrorCode::InvalidInput
        );
        let good = CaptureSettings {
            poll_interval_ms: 500,
            idle_threshold_secs: 120,
            session_gap_minutes: 15,
        };
        rt.update_capture_settings(good).unwrap();
    }
    let rt = Runtime::new(env.data.path(), env.adapter.clone()).unwrap();
    assert_eq!(rt.capture_settings().unwrap().session_gap_minutes, 15);
}

#[test]
fn lifecycle_through_runtime() {
    let env = Env::new();
    let rt = env.runtime();
    assert_eq!(
        rt.capture_status().state,
        CaptureState::Stopped,
        "never auto-starts"
    );
    assert_eq!(rt.start_capture().unwrap().state, CaptureState::Running);
    assert_eq!(rt.pause_capture().unwrap().state, CaptureState::Paused);
    assert_eq!(code(rt.pause_capture()), ErrorCode::InvalidInput);
    assert_eq!(rt.resume_capture().unwrap().state, CaptureState::Running);
    assert_eq!(rt.stop_capture().unwrap().state, CaptureState::Stopped);
    assert_eq!(code(rt.stop_capture()), ErrorCode::InvalidInput);
}

#[test]
fn activity_persists_across_restart() {
    let env = Env::new();
    {
        let rt = env.runtime();
        env.adapter.show(1, "fixture-a.exe", "Fixture window A");
        rt.start_capture().unwrap();
        assert!(wait_for(|| !rt.recent_activities(10).unwrap().is_empty()));
        env.adapter.show(2, "fixture-b.exe", "Fixture window B");
        assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 2));
        rt.shutdown(); // what the app does when its window closes
    }
    let rt = env.runtime();
    let rows = rt.recent_activities(10).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "Fixture window B");
    assert_eq!(rows[0].end_reason.as_deref(), Some("stopped"));
    assert_eq!(rows[1].end_reason.as_deref(), Some("switched"));
    assert_eq!(rt.applications().unwrap().len(), 2);
    let info = rt.database_info().unwrap();
    assert_eq!(info.schema_version, dtm_storage::LATEST_VERSION);
    assert!(info.fts5);
    assert_eq!(info.recovered_from, None);
}

#[test]
fn paused_capture_records_nothing_new() {
    let env = Env::new();
    let rt = env.runtime();
    env.adapter.show(1, "fixture-a.exe", "A");
    rt.start_capture().unwrap();
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 1));
    rt.pause_capture().unwrap();
    env.adapter.show(2, "fixture-b.exe", "B while paused");
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(rt.recent_activities(10).unwrap().len(), 1);
    rt.resume_capture().unwrap();
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 2));
    rt.stop_capture().unwrap();
}

#[test]
fn project_registration_imports_git_metadata() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let env = Env::new();
    let rt = env.runtime();
    let repo = env.dir("fixture-repo");
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
                .output()
                .unwrap()
                .status
                .success()
        );
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "Fixture commit"]);
    let p = rt.register_project(&repo, None).unwrap();
    assert_eq!(p.name, "fixture-repo");
    assert!(p.git_path.is_some());
    assert_eq!(
        code(rt.register_project(&repo, None)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.register_project(&env.dir("other"), Some(" "))),
        ErrorCode::InvalidInput
    );
    assert!(rt.wait_for_git_events_for_tests(2, Duration::from_secs(10)) >= 2);
    let events = rt.git_events(Some(p.id), 10).unwrap();
    assert!(
        events
            .iter()
            .any(|e| e.kind == "commit" && e.summary.as_deref() == Some("Fixture commit"))
    );
    assert!(
        events
            .iter()
            .any(|e| e.kind == "branch_changed" && e.branch.as_deref() == Some("main"))
    );
    rt.remove_project(p.id).unwrap();
    assert!(rt.projects().unwrap().is_empty());
}

#[test]
fn corrupt_database_is_recovered_and_reported() {
    let env = Env::new();
    std::fs::write(
        env.data.path().join(DATABASE_FILE_NAME),
        b"not a database, just synthetic junk bytes for the recovery test",
    )
    .unwrap();
    let rt = env.runtime();
    assert!(rt.database_info().unwrap().recovered_from.is_some());
}

#[test]
fn deletion_is_validated_and_refused_while_recording() {
    let env = Env::new();
    let rt = env.runtime();
    assert_eq!(
        code(rt.delete_activity_range(10, 10)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.delete_activity_range(-1, 10)),
        ErrorCode::InvalidInput
    );
    assert_eq!(code(rt.delete_all_activity("")), ErrorCode::InvalidInput);
    assert_eq!(
        code(rt.delete_all_activity("delete all")),
        ErrorCode::InvalidInput
    );
    rt.start_capture().unwrap();
    assert_eq!(
        code(rt.delete_activity_range(0, 10)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.delete_all_activity(DELETE_ALL_CONFIRMATION)),
        ErrorCode::InvalidInput
    );
    rt.pause_capture().unwrap();
    assert!(
        rt.delete_activity_range(0, 10).is_ok(),
        "allowed while paused"
    );
    rt.stop_capture().unwrap();
}

#[test]
fn delete_range_and_all_remove_recorded_activity_and_screenshot_files() {
    let env = Env::new();
    let rt = env.runtime();
    env.adapter.show(1, "fixture-a.exe", "Fixture A");
    rt.start_capture().unwrap();
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 1));
    env.adapter.show(2, "fixture-b.exe", "Fixture B");
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 2));
    rt.stop_capture().unwrap();

    let rows = rt.recent_activities(10).unwrap();
    let b_start = rows[0].started_at.0;
    let report = rt.delete_activity_range(b_start, b_start + 1).unwrap();
    assert_eq!(report.activities, 1);
    let left = rt.recent_activities(10).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].title, "Fixture A");

    // A screenshot row + file (screenshots are user-initiated; Phase 2 UI).
    let shots = env.data.path().join(SCREENSHOTS_DIR);
    std::fs::create_dir_all(&shots).unwrap();
    std::fs::write(shots.join("fixture.png"), b"x").unwrap();
    std::fs::write(env.work.path().join("outside.png"), b"x").unwrap();
    lock(&rt.db)
        .raw_execute_for_tests(
            "INSERT INTO screenshots (captured_at, file_name, width, height) VALUES \
             (5, 'fixture.png', 1, 1), (6, '../outside.png', 1, 1)",
        )
        .unwrap();

    let report = rt.delete_all_activity(DELETE_ALL_CONFIRMATION).unwrap();
    assert_eq!(report.activities, 1);
    assert_eq!(report.screenshots, 2);
    assert!(rt.recent_activities(10).unwrap().is_empty());
    assert!(rt.applications().unwrap().is_empty());
    assert!(
        !shots.join("fixture.png").exists(),
        "screenshot file removed"
    );
    assert!(
        env.work.path().join("outside.png").exists(),
        "path escape ignored"
    );

    // Recording works again after deleting everything.
    env.adapter.show(3, "fixture-c.exe", "Fixture C");
    rt.start_capture().unwrap();
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 1));
    rt.stop_capture().unwrap();
}

// ---- Phase 2 ---------------------------------------------------------------

fn record_three_windows(env: &Env, rt: &Runtime) -> Vec<ActivityRecord> {
    env.adapter.show(1, "editor.exe", "Quarterly report");
    rt.start_capture().unwrap();
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 1));
    env.adapter.show(2, "browser.exe", "Docs page");
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 2));
    env.adapter.show(1, "editor.exe", "Budget notes");
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 3));
    let mut rows = rt.recent_activities(10).unwrap();
    rows.reverse();
    rows
}

#[test]
#[allow(clippy::too_many_lines, reason = "one scenario, step by step")]
fn timeline_queries_filter_page_and_validate() {
    let env = Env::new();
    let rt = env.runtime();
    let rows = record_three_windows(&env, &rt);
    rt.stop_capture().unwrap();
    let all = ActivityQuery::default();

    let page = rt.query_activities(&all, Order::Oldest, None, 2).unwrap();
    assert_eq!(page.items.len(), 2);
    let rest = rt
        .query_activities(&all, Order::Oldest, page.next_cursor, 2)
        .unwrap();
    assert_eq!(rest.items.len(), 1);
    assert!(rest.next_cursor.is_none());

    let by_app = ActivityQuery {
        app_id: Some("EDITOR.EXE".into()),
        ..ActivityQuery::default()
    };
    assert_eq!(
        rt.query_activities(&by_app, Order::Newest, None, 10)
            .unwrap()
            .items
            .len(),
        2
    );
    let by_text = ActivityQuery {
        text: Some("budget".into()),
        ..ActivityQuery::default()
    };
    let found = rt
        .query_activities(&by_text, Order::Newest, None, 10)
        .unwrap();
    assert_eq!(found.items.len(), 1);
    assert_eq!(found.items[0].title, "Budget notes");
    let by_session = ActivityQuery {
        session_id: Some(rows[0].session_id),
        ..ActivityQuery::default()
    };
    assert_eq!(
        rt.query_activities(&by_session, Order::Oldest, None, 10)
            .unwrap()
            .items
            .len(),
        3
    );

    let bad = |q: ActivityQuery| code(rt.query_activities(&q, Order::Oldest, None, 10));
    assert_eq!(
        bad(ActivityQuery {
            start: Some(5),
            ..ActivityQuery::default()
        }),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        bad(ActivityQuery {
            start: Some(0),
            end: Some(MAX_RANGE_MS + 1),
            ..ActivityQuery::default()
        }),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        bad(ActivityQuery {
            project_id: Some(0),
            ..ActivityQuery::default()
        }),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        bad(ActivityQuery {
            text: Some("x".repeat(500)),
            ..ActivityQuery::default()
        }),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.query_activities(&all, Order::Oldest, None, 0)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.query_activities(&all, Order::Oldest, None, MAX_PAGE + 1)),
        ErrorCode::InvalidInput
    );

    // Detail and session navigation.
    let middle = rt.activity_detail(rows[1].id).unwrap();
    assert_eq!(middle.previous_id, Some(rows[0].id));
    assert_eq!(middle.next_id, Some(rows[2].id));
    assert_eq!((middle.session_index, middle.session_count), (2, 3));
    assert_eq!(code(rt.activity_detail(999_999)), ErrorCode::InvalidInput);

    // Buckets and sessions.
    let now = Timestamp::now().0;
    let buckets = rt
        .activity_buckets(&[now - 60_000, now + 60_000], &all)
        .unwrap();
    assert_eq!(buckets[0].activity_count, 3);
    assert_eq!(
        code(rt.activity_buckets(&[now], &all)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.activity_buckets(&[now, now], &all)),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.activity_buckets(&[0, MAX_RANGE_MS + 1], &all)),
        ErrorCode::InvalidInput
    );
    let sessions = rt.sessions(now - 60_000, now + 60_000).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].activity_count, 3);
}

fn image() -> RawImage {
    RawImage {
        width: 4,
        height: 3,
        rgba: vec![200; 4 * 3 * 4],
    }
}

#[test]
fn screenshots_are_stored_linked_listed_read_and_deleted() {
    let env = Env::new();
    let rt = env.runtime();
    *env.adapter.screen.lock().unwrap() = Some(image());
    env.adapter.show(1, "editor.exe", "Quarterly report");
    rt.start_capture().unwrap();
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 1));

    let shot = rt.take_screenshot(Some((10, 10))).unwrap();
    assert_eq!((shot.width, shot.height), (4, 3));
    assert_eq!(
        shot.title.as_deref(),
        Some("Quarterly report"),
        "linked to the activity in front"
    );
    assert!(shot.session_id.is_some());
    let png = rt.screenshot_png(shot.id).unwrap();
    assert_eq!(&png[..4], b"\x89PNG");
    let dir = env.data.path().join(SCREENSHOTS_DIR);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(rt.list_screenshots(None, 10).unwrap().len(), 1);

    // Shown in the activity detail.
    let activity = rt.recent_activities(1).unwrap()[0].id;
    assert_eq!(rt.activity_detail(activity).unwrap().screenshots.len(), 1);

    rt.delete_screenshot(shot.id).unwrap();
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "file removed");
    assert!(rt.list_screenshots(None, 10).unwrap().is_empty());
    assert_eq!(code(rt.delete_screenshot(shot.id)), ErrorCode::InvalidInput);
    assert_eq!(code(rt.screenshot_png(shot.id)), ErrorCode::InvalidInput);
    rt.stop_capture().unwrap();

    // Works while not recording too (explicit user action), without links.
    let loose = rt.take_screenshot(None).unwrap();
    assert!(loose.activity_id.is_none());
    let report = rt.delete_all_activity(DELETE_ALL_CONFIRMATION).unwrap();
    assert_eq!(report.screenshots, 1);
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        0,
        "delete all removes files"
    );
}

#[test]
fn screenshots_respect_privacy_and_report_failures() {
    let env = Env::new();
    let rt = env.runtime();
    *env.adapter.screen.lock().unwrap() = Some(image());
    env.adapter
        .show(1, "editor.exe", "New Incognito Tab - Google Chrome");
    assert_eq!(code(rt.take_screenshot(None)), ErrorCode::PrivacyBlocked);
    rt.add_exclusion("exclude_app", "secret.exe").unwrap();
    env.adapter.show(2, "secret.exe", "Vault");
    assert_eq!(code(rt.take_screenshot(None)), ErrorCode::PrivacyBlocked);
    rt.add_exclusion("exclude_title", "salary").unwrap();
    env.adapter.show(3, "editor.exe", "Salary review.xlsx");
    assert_eq!(code(rt.take_screenshot(None)), ErrorCode::PrivacyBlocked);

    // Not in front but visible: still blocked, because the capture shows it.
    env.adapter.show(4, "editor.exe", "Notes");
    env.adapter.others.lock().unwrap().push(ForegroundWindow {
        pid: 9,
        app_id: "secret.exe".into(),
        app_name: "Secret".into(),
        exe_path: None,
        title: "Vault".into(),
        process_started_at: None,
    });
    assert_eq!(code(rt.take_screenshot(None)), ErrorCode::PrivacyBlocked);
    env.adapter.others.lock().unwrap().clear();
    assert!(rt.take_screenshot(None).is_ok(), "allowed once it is gone");
    rt.delete_all_activity(DELETE_ALL_CONFIRMATION).unwrap();

    *env.adapter.screen.lock().unwrap() = None;
    assert_eq!(code(rt.take_screenshot(None)), ErrorCode::Internal);
    let dir = env.data.path().join(SCREENSHOTS_DIR);
    assert!(
        !dir.exists() || std::fs::read_dir(&dir).unwrap().count() == 0,
        "nothing written"
    );
    assert!(rt.list_screenshots(None, 10).unwrap().is_empty());
    assert_eq!(code(rt.list_screenshots(None, 0)), ErrorCode::InvalidInput);
}

fn browser_event(url: &str, title: &str) -> String {
    serde_json::json!({
        "type": "event", "v": 1, "kind": "navigation", "url": url, "title": title,
        "tab_id": 7, "incognito": false, "ts": Timestamp::now().0
    })
    .to_string()
}

fn outcome(rt: &Runtime, line: &str) -> serde_json::Value {
    let reply: serde_json::Value = serde_json::from_str(&rt.handle_browser_message(line)).unwrap();
    reply
        .get("outcome")
        .cloned()
        .unwrap_or_else(|| reply["error"].clone())
}

#[test]
#[allow(clippy::too_many_lines, reason = "one scenario, step by step")]
fn browser_messages_follow_enable_pause_recording_and_privacy() {
    let env = Env::new();
    let rt = env.runtime();
    let docs = browser_event("https://docs.example.com/guide?q=secret#x", "Guide");
    assert_eq!(outcome(&rt, &docs), "disabled", "off by default");

    rt.set_browser_enabled(true).unwrap();
    assert_eq!(outcome(&rt, &docs), "not_recording");

    env.adapter.show(1, "chrome.exe", "Guide - Google Chrome");
    rt.start_capture().unwrap();
    assert!(wait_for(|| rt.recent_activities(10).unwrap().len() == 1));
    assert_eq!(outcome(&rt, &docs), "stored");
    assert_eq!(outcome(&rt, &docs), "duplicate", "repeat notification");

    let now = Timestamp::now().0;
    let stored = rt.browser_events(now - 60_000, now + 60_000, 10).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].url, "https://docs.example.com/guide",
        "query and fragment removed"
    );
    assert_eq!(stored[0].domain, "docs.example.com");
    assert!(
        stored[0].activity_id.is_some(),
        "linked to the Chrome activity"
    );

    rt.set_browser_paused(true).unwrap();
    assert_eq!(
        outcome(&rt, &browser_event("https://example.com/a", "A")),
        "paused"
    );
    rt.set_browser_paused(false).unwrap();

    let mut incognito: serde_json::Value =
        serde_json::from_str(&browser_event("https://example.com/b", "B")).unwrap();
    incognito["incognito"] = true.into();
    assert_eq!(outcome(&rt, &incognito.to_string()), "excluded");
    assert_eq!(
        outcome(&rt, &browser_event("chrome://settings", "Settings")),
        "rejected"
    );
    rt.add_exclusion("exclude_title", "bank").unwrap();
    assert_eq!(
        outcome(&rt, &browser_event("https://mybank.example/", "Home")),
        "excluded"
    );

    let mut extra: serde_json::Value =
        serde_json::from_str(&browser_event("https://example.com/c", "C")).unwrap();
    extra["page_text"] = "should not be accepted".into();
    assert_eq!(
        outcome(&rt, &extra.to_string()),
        "invalid_message",
        "unknown fields refused"
    );
    assert_eq!(outcome(&rt, "not json"), "invalid_message");
    assert_eq!(
        outcome(&rt, r#"{"type":"status","v":9}"#),
        "unsupported_version"
    );

    let status: serde_json::Value =
        serde_json::from_str(&rt.handle_browser_message(r#"{"type":"status","v":1}"#)).unwrap();
    assert_eq!(status["status"]["enabled"], true);
    assert_eq!(status["status"]["recording"], true);

    rt.pause_capture().unwrap();
    assert_eq!(
        outcome(&rt, &browser_event("https://example.com/d", "D")),
        "not_recording"
    );
    rt.stop_capture().unwrap();
    assert_eq!(
        rt.browser_events(now - 60_000, now + 60_000, 10)
            .unwrap()
            .len(),
        1
    );
    let s = rt.browser_status(false, None).unwrap();
    assert!(s.enabled && s.last_contact_at.is_some() && s.last_event_at.is_some());
}

#[test]
fn browser_settings_persist_and_disable_clears_pause() {
    let env = Env::new();
    {
        let rt = env.runtime();
        rt.set_browser_enabled(true).unwrap();
        rt.set_browser_paused(true).unwrap();
    }
    let rt = env.runtime();
    assert_eq!(
        rt.browser_settings(),
        BrowserSettings {
            enabled: true,
            paused: true
        }
    );
    rt.set_browser_enabled(false).unwrap();
    assert_eq!(rt.browser_settings(), BrowserSettings::default());
}

#[test]
fn analytics_uses_stored_activity_and_validates_days() {
    let env = Env::new();
    let rt = env.runtime();
    record_three_windows(&env, &rt);
    rt.stop_capture().unwrap();
    let now = Timestamp::now().0;
    let day = 86_400_000;
    let start = now - now % day;
    let all = ActivityQuery::default();
    let r = rt.analytics(&[start, start + day], &all).unwrap();
    assert_eq!(r.totals.activity_count, 3);
    assert_eq!(r.apps.len(), 2);
    assert_eq!(r.totals.session_count, 1);
    assert_eq!(r.days[0].active_ms, r.totals.active_ms);

    let editor = ActivityQuery {
        app_id: Some("editor.exe".into()),
        ..ActivityQuery::default()
    };
    assert_eq!(
        rt.analytics(&[start, start + day], &editor)
            .unwrap()
            .totals
            .activity_count,
        2
    );

    let bad = |edges: &[i64]| code(rt.analytics(edges, &all));
    assert_eq!(bad(&[start]), ErrorCode::InvalidInput);
    assert_eq!(
        bad(&[start, start + 3_600_000]),
        ErrorCode::InvalidInput,
        "not a day"
    );
    assert_eq!(bad(&[start + day, start]), ErrorCode::InvalidInput);
    let year: Vec<i64> = (0..=367).map(|d| start + d * day).collect();
    assert_eq!(bad(&year), ErrorCode::InvalidInput, "more than 366 days");
    assert!(
        rt.analytics(&year[..=366], &all).is_ok(),
        "a full leap year is allowed"
    );
}

#[test]
fn knowledge_graph_validates_queries_and_reads_stored_data() {
    let env = Env::new();
    let rt = env.runtime();
    record_three_windows(&env, &rt);
    rt.stop_capture().unwrap();

    let g = rt
        .knowledge_graph(&crate::KnowledgeGraphQuery::default())
        .unwrap();
    assert!(g.counts.applications >= 2);
    assert!(g.nodes.iter().any(|n| n.id == "app:editor.exe"));
    assert!(!g.edges.is_empty());

    assert_eq!(
        code(rt.knowledge_graph(&crate::KnowledgeGraphQuery {
            start: Some(100),
            end: None,
            ..Default::default()
        })),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.knowledge_graph(&crate::KnowledgeGraphQuery {
            limit_per_kind: Some(0),
            ..Default::default()
        })),
        ErrorCode::InvalidInput
    );
    assert_eq!(
        code(rt.knowledge_graph(&crate::KnowledgeGraphQuery {
            limit_per_kind: Some(500),
            ..Default::default()
        })),
        ErrorCode::InvalidInput
    );
}

mod ai;
mod maintenance;

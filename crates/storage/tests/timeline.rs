//! Phase 2 storage: timeline queries, buckets, sessions, detail, browser
//! events, screenshots and the v2 → v3 migration.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use dtm_core::records::ActivityCursor;
use dtm_core::time::Timestamp;
use dtm_storage::{
    ActivityFilter, ActivityStart, DATABASE_FILE_NAME, Database, LATEST_VERSION, NewBrowserEvent,
    NewScreenshot, SortOrder,
};

const MIN: i64 = 60_000;

fn mem() -> Database {
    Database::open_in_memory().expect("db")
}

struct Seed {
    db: Database,
    s1: i64,
    s2: i64,
    ids: Vec<i64>,
    project: i64,
}

/// Session 1 (t=0..30m): editor "Report draft" 0–10m, browser "Docs" 10–20m,
/// editor "Budget sheet" 20–30m (project). Session 2 (t=60m..): browser
/// "News" 60–70m, then an open editor activity from 70m.
/// Session, app id, app name, title, start minute, end, project.
type Row<'a> = (
    i64,
    &'a str,
    &'a str,
    &'a str,
    i64,
    Option<i64>,
    Option<i64>,
);

fn seeded() -> Seed {
    let db = mem();
    let project = db
        .insert_project("Budget", "C:/example/budget", None, Timestamp(0))
        .unwrap()
        .id;
    let s1 = db.start_session(Timestamp(0)).unwrap();
    let s2 = db.start_session(Timestamp(60 * MIN)).unwrap();
    let rows: [Row; 5] = [
        (
            s1,
            "editor.exe",
            "Editor",
            "Report draft",
            0,
            Some(10 * MIN),
            None,
        ),
        (
            s1,
            "browser.exe",
            "Browser",
            "Docs",
            10 * MIN,
            Some(20 * MIN),
            None,
        ),
        (
            s1,
            "editor.exe",
            "Editor",
            "Budget sheet",
            20 * MIN,
            Some(30 * MIN),
            Some(project),
        ),
        (
            s2,
            "browser.exe",
            "Browser",
            "News",
            60 * MIN,
            Some(70 * MIN),
            None,
        ),
        (s2, "editor.exe", "Editor", "Notes", 70 * MIN, None, None),
    ];
    let mut ids = Vec::new();
    for (session, app, name, title, start, end, proj) in rows {
        let id = db
            .start_activity(&ActivityStart {
                app_id: app,
                app_name: name,
                exe_path: Some("C:/example/app.exe"),
                title,
                started_at: Timestamp(start),
                session_id: session,
                project_id: proj,
            })
            .unwrap()
            .unwrap();
        if let Some(e) = end {
            db.end_activity(id, Timestamp(e), "switched").unwrap();
        }
        ids.push(id);
    }
    db.end_session(s1, Timestamp(30 * MIN), "inactive").unwrap();
    Seed {
        db,
        s1,
        s2,
        ids,
        project,
    }
}

fn all() -> ActivityFilter {
    ActivityFilter::default()
}

fn titles(page: &dtm_core::records::ActivityPage) -> Vec<&str> {
    page.items.iter().map(|a| a.title.as_str()).collect()
}

#[test]
fn query_filters_by_range_app_project_session_and_text() {
    let s = seeded();
    let q = |f: ActivityFilter| {
        s.db.query_activities(&f, SortOrder::OldestFirst, None, 100)
            .unwrap()
    };

    let range = q(ActivityFilter {
        start: Some(Timestamp(15 * MIN)),
        end: Some(Timestamp(65 * MIN)),
        ..all()
    });
    assert_eq!(
        titles(&range),
        ["Docs", "Budget sheet", "News"],
        "overlap, not just start"
    );

    let app = q(ActivityFilter {
        app_id: Some("browser.exe".into()),
        ..all()
    });
    assert_eq!(titles(&app), ["Docs", "News"]);

    let project = q(ActivityFilter {
        project_id: Some(s.project),
        ..all()
    });
    assert_eq!(titles(&project), ["Budget sheet"]);

    let session = q(ActivityFilter {
        session_id: Some(s.s2),
        ..all()
    });
    assert_eq!(titles(&session), ["News", "Notes"]);

    let text = q(ActivityFilter {
        text: Some("budg".into()),
        ..all()
    });
    assert_eq!(titles(&text), ["Budget sheet"], "prefix match on title");

    let by_app_name = q(ActivityFilter {
        text: Some("browser".into()),
        ..all()
    });
    assert_eq!(
        titles(&by_app_name),
        ["Docs", "News"],
        "matches application name"
    );

    let combined = q(ActivityFilter {
        text: Some("editor".into()),
        session_id: Some(s.s1),
        ..all()
    });
    assert_eq!(titles(&combined), ["Report draft", "Budget sheet"]);
}

#[test]
fn search_text_cannot_inject_fts_syntax() {
    let s = seeded();
    for text in ["\"", "NEAR(", "*", "a OR b", "title:x", "-", "')--"] {
        let page =
            s.db.query_activities(
                &ActivityFilter {
                    text: Some(text.into()),
                    ..all()
                },
                SortOrder::NewestFirst,
                None,
                10,
            )
            .unwrap_or_else(|e| panic!("{text:?} failed: {e}"));
        assert!(page.items.len() <= 5);
    }
}

#[test]
fn keyset_pagination_walks_all_rows_in_both_orders() {
    let s = seeded();
    for order in [SortOrder::OldestFirst, SortOrder::NewestFirst] {
        let mut seen = Vec::new();
        let mut cursor: Option<ActivityCursor> = None;
        loop {
            let page = s.db.query_activities(&all(), order, cursor, 2).unwrap();
            assert!(page.items.len() <= 2);
            seen.extend(page.items.iter().map(|a| a.id));
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        let mut expected = s.ids.clone();
        if order == SortOrder::NewestFirst {
            expected.reverse();
        }
        assert_eq!(seen, expected);
    }
}

#[test]
fn buckets_split_time_across_boundaries() {
    let s = seeded();
    let b: Vec<Timestamp> = [0, 15, 30, 60, 90]
        .iter()
        .map(|m| Timestamp(m * MIN))
        .collect();
    let now = Timestamp(80 * MIN);
    let buckets = s.db.activity_buckets(&b, &all(), now).unwrap();
    assert_eq!(buckets.len(), 4);
    assert_eq!(buckets[0].active_ms, 15 * MIN);
    assert_eq!(buckets[0].activity_count, 2, "Report draft + start of Docs");
    assert_eq!(buckets[0].top_apps[0].app_id, "editor.exe");
    assert_eq!(buckets[0].top_apps[0].active_ms, 10 * MIN);
    assert_eq!(buckets[1].active_ms, 15 * MIN);
    assert_eq!(buckets[2].active_ms, 0, "gap between sessions");
    assert_eq!(buckets[2].activity_count, 0);
    // News 10m + open Notes counted until `now` (10m).
    assert_eq!(buckets[3].active_ms, 20 * MIN);

    let filtered =
        s.db.activity_buckets(
            &b,
            &ActivityFilter {
                app_id: Some("browser.exe".into()),
                ..all()
            },
            now,
        )
        .unwrap();
    let total: i64 = filtered.iter().map(|b| b.active_ms).sum();
    assert_eq!(total, 20 * MIN);
}

#[test]
fn session_summaries_count_activities_and_time() {
    let s = seeded();
    let sessions =
        s.db.session_summaries(Timestamp(0), Timestamp(120 * MIN), Timestamp(80 * MIN))
            .unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].id, s.s1);
    assert_eq!(sessions[0].activity_count, 3);
    assert_eq!(sessions[0].active_ms, 30 * MIN);
    assert_eq!(sessions[1].activity_count, 2);
    assert_eq!(sessions[1].active_ms, 20 * MIN);
    assert!(sessions[1].ended_at.is_none());
}

#[test]
fn detail_has_session_position_neighbours_and_related_records() {
    let s = seeded();
    let docs = s.ids[1];
    s.db.insert_browser_event(&NewBrowserEvent {
        occurred_at: Timestamp(12 * MIN),
        kind: "navigation",
        url: "https://docs.example.com/guide",
        domain: "docs.example.com",
        title: "Guide",
        browser: "chrome",
        session_id: Some(s.s1),
        activity_id: Some(docs),
    })
    .unwrap();
    s.db.insert_screenshot(&NewScreenshot {
        captured_at: Timestamp(15 * MIN),
        file_name: "a.png",
        width: 10,
        height: 10,
        session_id: Some(s.s1),
        activity_id: Some(docs),
    })
    .unwrap();

    let d =
        s.db.activity_detail(docs, Timestamp(80 * MIN))
            .unwrap()
            .unwrap();
    assert_eq!(d.activity.title, "Docs");
    assert_eq!(d.exe_path.as_deref(), Some("C:/example/app.exe"));
    assert_eq!(d.session.id, s.s1);
    assert_eq!((d.session_index, d.session_count), (2, 3));
    assert_eq!(d.previous_id, Some(s.ids[0]));
    assert_eq!(d.next_id, Some(s.ids[2]));
    assert_eq!(d.browser_events.len(), 1);
    assert_eq!(d.screenshots.len(), 1);
    assert_eq!(d.screenshots[0].title.as_deref(), Some("Docs"));

    let first =
        s.db.activity_detail(s.ids[0], Timestamp(80 * MIN))
            .unwrap()
            .unwrap();
    assert_eq!(first.previous_id, None, "no neighbour across sessions");
    let last_of_s1 =
        s.db.activity_detail(s.ids[2], Timestamp(80 * MIN))
            .unwrap()
            .unwrap();
    assert_eq!(last_of_s1.next_id, None);
    assert!(s.db.activity_detail(9_999, Timestamp(0)).unwrap().is_none());
}

fn browser_event<'a>(at: i64, url: &'a str, title: &'a str) -> NewBrowserEvent<'a> {
    NewBrowserEvent {
        occurred_at: Timestamp(at),
        kind: "navigation",
        url,
        domain: "example.com",
        title,
        browser: "chrome",
        session_id: None,
        activity_id: None,
    }
}

#[test]
fn browser_events_dedupe_repeats_and_are_searchable_and_deletable() {
    let db = mem();
    assert!(
        db.insert_browser_event(&browser_event(1, "https://example.com/a", "A"))
            .unwrap()
            .is_some()
    );
    assert!(
        db.insert_browser_event(&browser_event(2, "https://example.com/a", "A"))
            .unwrap()
            .is_none(),
        "repeat of the latest event ignored"
    );
    assert!(
        db.insert_browser_event(&browser_event(3, "https://example.com/a", "A (1)"))
            .unwrap()
            .is_some(),
        "title change kept"
    );
    assert!(
        db.insert_browser_event(&browser_event(4, "https://example.com/b", "B"))
            .unwrap()
            .is_some()
    );
    assert!(
        db.insert_browser_event(&browser_event(5, "https://example.com/a", "A (1)"))
            .unwrap()
            .is_some(),
        "returning to an earlier page is a new event"
    );
    let rows = db
        .browser_events_in_range(Timestamp(0), Timestamp(10), 10)
        .unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].domain, "example.com");
    assert_eq!(db.last_browser_event_at().unwrap(), Some(Timestamp(5)));
    assert_eq!(db.fts_match("browser", "\"B\"", 10).unwrap().len(), 1);

    let report = db.delete_range(Timestamp(0), Timestamp(4)).unwrap();
    assert_eq!(report.browser_events, 2);
    assert!(
        db.fts_match("browser", "\"A\"", 10).unwrap().len() == 1,
        "index follows rows"
    );
    db.delete_all_activity().unwrap();
    assert_eq!(db.count_rows_for_tests("browser_events").unwrap(), 0);
    assert_eq!(db.count_rows_for_tests("activity_fts").unwrap(), 0);
}

#[test]
fn screenshots_round_trip_page_and_delete() {
    let db = mem();
    for i in 1..=3 {
        db.insert_screenshot(&NewScreenshot {
            captured_at: Timestamp(i * 100),
            file_name: &format!("shot-{i}.png"),
            width: 1920,
            height: 1080,
            session_id: None,
            activity_id: None,
        })
        .unwrap();
    }
    let page = db.list_screenshots(None, 2).unwrap();
    assert_eq!(
        page.iter().map(|s| s.captured_at.0).collect::<Vec<_>>(),
        [300, 200]
    );
    let rest = db
        .list_screenshots(Some((page[1].captured_at, page[1].id)), 2)
        .unwrap();
    assert_eq!(rest.len(), 1);
    let (rec, file) = db.get_screenshot(rest[0].id).unwrap().unwrap();
    assert_eq!((rec.width, file.as_str()), (1920, "shot-1.png"));
    assert_eq!(
        db.delete_screenshot(rec.id).unwrap().as_deref(),
        Some("shot-1.png")
    );
    assert_eq!(db.delete_screenshot(rec.id).unwrap(), None);
    assert_eq!(
        db.screenshots_in_range(Timestamp(0), Timestamp(1_000), 10)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn v2_database_migrates_to_latest_without_losing_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(DATABASE_FILE_NAME);
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(include_str!("../migrations/0001_initial.sql"))
            .unwrap();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE activity_fts USING fts5(text, kind UNINDEXED, ref_id UNINDEXED);\
             INSERT INTO settings(key, value) VALUES ('storage.fts5', 'true');\
             INSERT INTO browser_events (occurred_at, url, title) VALUES (5, 'https://example.com/', 'Old');\
             INSERT INTO screenshots (captured_at, file_name, width, height) VALUES (6, 'old.png', 1, 1);\
             INSERT INTO sessions (started_at) VALUES (1);\
             INSERT INTO applications (app_key, display_name, first_seen_at) VALUES ('a.exe', 'A', 1);\
             INSERT INTO activities (session_id, application_id, title, started_at) VALUES (1, 1, 'Kept', 1);\
             PRAGMA user_version = 2;",
        )
        .unwrap();
    }
    let (db, _) = Database::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), LATEST_VERSION);
    let browser = db
        .browser_events_in_range(Timestamp(0), Timestamp(10), 10)
        .unwrap();
    assert_eq!(browser.len(), 1);
    assert_eq!(browser[0].kind, "navigation", "default for old rows");
    assert_eq!(db.list_screenshots(None, 10).unwrap().len(), 1);
    assert_eq!(db.recent_activities(10).unwrap()[0].title, "Kept");
}

//! Analytics calculations: overlap removal, idle, day and hour boundaries,
//! filters, browser domains and session bins.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use dtm_core::time::Timestamp;
use dtm_storage::{ActivityFilter, ActivityStart, Database, NewBrowserEvent, SESSION_BIN_EDGES_MS};

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;

fn activity(
    db: &Database,
    session: i64,
    app: &str,
    title: &str,
    start: i64,
    end: Option<(i64, &str)>,
    project: Option<i64>,
) -> i64 {
    let id = db
        .start_activity(&ActivityStart {
            app_id: app,
            app_name: &format!("{app} name"),
            exe_path: None,
            title,
            started_at: Timestamp(start),
            session_id: session,
            project_id: project,
        })
        .unwrap()
        .unwrap();
    if let Some((e, reason)) = end {
        db.end_activity(id, Timestamp(e), reason).unwrap();
    }
    id
}

fn edges(days: i64) -> Vec<Timestamp> {
    (0..=days).map(|d| Timestamp(d * DAY)).collect()
}

#[test]
fn empty_database_gives_zero_totals() {
    let db = Database::open_in_memory().unwrap();
    let r = db
        .analytics(&edges(7), &ActivityFilter::default(), Timestamp(8 * DAY))
        .unwrap();
    assert_eq!(r.totals.active_ms, 0);
    assert_eq!(r.days.len(), 7);
    assert!(
        r.days
            .iter()
            .all(|d| d.hours.len() == 24 && d.active_ms == 0)
    );
    assert!(r.apps.is_empty() && r.domains.is_empty());
    assert_eq!(r.session_bins.len(), SESSION_BIN_EDGES_MS.len() + 1);
    assert!(r.session_bins.iter().all(|b| b.sessions == 0));
}

#[test]
fn measures_time_per_day_hour_app_and_project_without_double_counting() {
    let db = Database::open_in_memory().unwrap();
    let project = db
        .insert_project("Budget", "C:/example/budget", None, Timestamp(0))
        .unwrap()
        .id;
    let s = db.start_session(Timestamp(0)).unwrap();
    // 23:30–00:30 across midnight (editor, project) → 30 min on each day.
    activity(
        &db,
        s,
        "editor.exe",
        "Plan",
        DAY - 30 * MIN,
        Some((DAY + 30 * MIN, "switched")),
        Some(project),
    );
    // Overlaps the previous one by 10 minutes: only 20 new minutes count.
    activity(
        &db,
        s,
        "browser.exe",
        "Docs",
        DAY + 20 * MIN,
        Some((DAY + 50 * MIN, "idle")),
        None,
    );
    // After 40 minutes idle, 10 more minutes.
    activity(
        &db,
        s,
        "editor.exe",
        "Plan 2",
        DAY + 90 * MIN,
        Some((DAY + 100 * MIN, "stopped")),
        Some(project),
    );

    let r = db
        .analytics(&edges(3), &ActivityFilter::default(), Timestamp(10 * DAY))
        .unwrap();
    assert_eq!(
        r.totals.active_ms,
        30 * MIN + 30 * MIN + 20 * MIN + 10 * MIN
    );
    assert_eq!(r.totals.overlap_removed_ms, 10 * MIN);
    assert_eq!(r.totals.idle_ms, 40 * MIN);
    assert_eq!(r.totals.in_progress_ms, 0);
    assert_eq!(
        (
            r.totals.activity_count,
            r.totals.session_count,
            r.totals.app_count
        ),
        (3, 1, 2)
    );
    assert_eq!(r.days[0].active_ms, 30 * MIN);
    assert_eq!(r.days[0].hours[23], 30 * MIN);
    assert_eq!(r.days[1].active_ms, 30 * MIN + 20 * MIN + 10 * MIN);
    assert_eq!(r.days[1].hours[0], 50 * MIN);
    assert_eq!(r.days[1].hours[1], 10 * MIN);
    assert_eq!(
        r.days.iter().map(|d| d.active_ms).sum::<i64>(),
        r.totals.active_ms,
        "days add up"
    );
    assert_eq!(
        r.days.iter().flat_map(|d| d.hours.iter()).sum::<i64>(),
        r.totals.active_ms,
        "hours add up"
    );
    assert_eq!(r.apps[0].app_id, "editor.exe");
    assert_eq!(r.apps[0].active_ms, 70 * MIN);
    assert_eq!(r.apps[1].active_ms, 20 * MIN);
    assert_eq!(r.projects[0].project_name.as_deref(), Some("Budget"));
    assert_eq!(r.projects[0].active_ms, 70 * MIN);
    assert_eq!(r.projects[1].project_id, None);
    assert_eq!(
        r.session_bins[4].sessions, 1,
        "90 minutes is in the 1–2 h bin"
    );
    assert_eq!(r.session_bins[4].latest_session_id, Some(s));
}

#[test]
fn range_boundaries_clip_and_open_activity_counts_until_now() {
    let db = Database::open_in_memory().unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    activity(
        &db,
        s,
        "editor.exe",
        "Before",
        2 * DAY - 2 * HOUR,
        Some((2 * DAY + HOUR, "switched")),
        None,
    );
    activity(&db, s, "editor.exe", "Open", 2 * DAY + 2 * HOUR, None, None);
    let now = Timestamp(2 * DAY + 3 * HOUR);
    let range: Vec<Timestamp> = vec![Timestamp(2 * DAY), Timestamp(3 * DAY)];
    let r = db
        .analytics(&range, &ActivityFilter::default(), now)
        .unwrap();
    assert_eq!(
        r.totals.active_ms,
        HOUR + HOUR,
        "clipped at the range start, open one until now"
    );
    assert_eq!(r.totals.in_progress_ms, HOUR);
    assert_eq!(r.days[0].hours[0], HOUR);
    assert_eq!(r.days[0].hours[2], HOUR);
}

#[test]
fn long_day_folds_the_extra_hour_into_the_last() {
    let db = Database::open_in_memory().unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    activity(
        &db,
        s,
        "editor.exe",
        "Late",
        24 * HOUR + 10 * MIN,
        Some((24 * HOUR + 40 * MIN, "stopped")),
        None,
    );
    // A 25-hour local day (clocks went back).
    let r = db
        .analytics(
            &[Timestamp(0), Timestamp(25 * HOUR)],
            &ActivityFilter::default(),
            Timestamp(DAY * 2),
        )
        .unwrap();
    assert_eq!(r.days[0].hours[23], 30 * MIN);
    assert_eq!(r.totals.active_ms, 30 * MIN);
}

#[test]
fn filters_and_browser_domains() {
    let db = Database::open_in_memory().unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    let browser = activity(
        &db,
        s,
        "chrome.exe",
        "Docs",
        HOUR,
        Some((HOUR + 30 * MIN, "switched")),
        None,
    );
    activity(
        &db,
        s,
        "editor.exe",
        "Notes",
        HOUR + 30 * MIN,
        Some((2 * HOUR, "stopped")),
        None,
    );
    for (at, url, domain) in [
        (HOUR, "https://docs.example.com/a", "docs.example.com"),
        (HOUR + 10 * MIN, "https://example.org/", "example.org"),
        (
            HOUR + 15 * MIN,
            "https://docs.example.com/b",
            "docs.example.com",
        ),
    ] {
        db.insert_browser_event(&NewBrowserEvent {
            occurred_at: Timestamp(at),
            kind: "navigation",
            url,
            domain,
            title: "Page",
            browser: "chrome",
            session_id: Some(s),
            activity_id: Some(browser),
        })
        .unwrap();
    }
    let all = db
        .analytics(&edges(1), &ActivityFilter::default(), Timestamp(DAY))
        .unwrap();
    assert_eq!(all.domains[0].domain, "docs.example.com");
    assert_eq!(all.domains[0].visits, 2);
    // 10 min until example.org, then 15 min until the browser activity ends.
    assert_eq!(all.domains[0].estimated_ms, 10 * MIN + 15 * MIN);
    assert_eq!(all.domains[1].estimated_ms, 5 * MIN);
    assert_eq!(all.domains[0].last_visit_at, Timestamp(HOUR + 15 * MIN));

    let editor_only = ActivityFilter {
        app_id: Some("editor.exe".into()),
        ..ActivityFilter::default()
    };
    let r = db
        .analytics(&edges(1), &editor_only, Timestamp(DAY))
        .unwrap();
    assert_eq!(r.totals.active_ms, 30 * MIN);
    assert!(
        r.domains.is_empty(),
        "pages belong to the browser activity, not the editor"
    );
    assert_eq!(r.apps.len(), 1);
}

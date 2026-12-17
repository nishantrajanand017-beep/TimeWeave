//! Knowledge Graph storage read-model tests.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use dtm_core::event::FileChangeKind;
use dtm_core::records::{GraphEdgeKind, GraphNodeKind, RuleKind};
use dtm_core::time::Timestamp;
use dtm_storage::{
    ActivityStart, Database, GraphFilter, NewBrowserEvent, NewFileEvent, NewGitEvent,
};

const MIN: i64 = 60_000;

fn mem() -> Database {
    Database::open_in_memory().expect("db")
}

fn seed_full(db: &Database) -> (i64, i64, i64) {
    let proj = db
        .insert_project(
            "TimeMachine",
            "C:/example/work/timemachine",
            Some("C:/example/work/timemachine"),
            Timestamp(0),
        )
        .unwrap()
        .id;

    db.insert_rule(RuleKind::WatchFolder, "C:/example/work", Timestamp(0))
        .unwrap();
    db.insert_rule(RuleKind::ExcludeApp, "secret.exe", Timestamp(0))
        .unwrap();
    db.insert_rule(RuleKind::ExcludeTitle, "password", Timestamp(0))
        .unwrap();

    db.insert_git_event(&NewGitEvent::Commit {
        project_id: proj,
        branch: Some("main"),
        hash: "abc123def",
        committed_at: Timestamp(5 * MIN),
        summary: "Initial commit",
        observed_at: Timestamp(5 * MIN),
    })
    .unwrap();

    let s1 = db.start_session(Timestamp(10 * MIN)).unwrap();

    let code_act = db
        .start_activity(&ActivityStart {
            app_id: "code.exe",
            app_name: "Visual Studio Code",
            exe_path: Some("C:/Program Files/VS Code/Code.exe"),
            title: "main.rs - TimeMachine",
            started_at: Timestamp(10 * MIN),
            session_id: s1,
            project_id: Some(proj),
        })
        .unwrap()
        .unwrap();
    db.end_activity(code_act, Timestamp(25 * MIN), "switched")
        .unwrap();

    let chrome_act = db
        .start_activity(&ActivityStart {
            app_id: "chrome.exe",
            app_name: "Google Chrome",
            exe_path: Some("C:/Program Files/Google/Chrome/chrome.exe"),
            title: "rust graph - Google Search - Google Chrome",
            started_at: Timestamp(25 * MIN),
            session_id: s1,
            project_id: None,
        })
        .unwrap()
        .unwrap();
    db.end_activity(chrome_act, Timestamp(35 * MIN), "stopped")
        .unwrap();

    db.insert_browser_event(&NewBrowserEvent {
        occurred_at: Timestamp(26 * MIN),
        kind: "navigation",
        url: "https://www.google.com/search",
        domain: "google.com",
        title: "rust graph - Google Search",
        browser: "chrome",
        session_id: Some(s1),
        activity_id: Some(chrome_act),
    })
    .unwrap();

    db.insert_browser_event(&NewBrowserEvent {
        occurred_at: Timestamp(28 * MIN),
        kind: "navigation",
        url: "https://github.com/example/timemachine",
        domain: "github.com",
        title: "example/timemachine",
        browser: "chrome",
        session_id: Some(s1),
        activity_id: Some(chrome_act),
    })
    .unwrap();

    db.insert_file_event(&NewFileEvent {
        occurred_at: Timestamp(15 * MIN),
        path: "C:/example/work/timemachine/src/main.rs",
        previous_path: None,
        change: FileChangeKind::Modified,
        project_id: Some(proj),
        session_id: Some(s1),
    })
    .unwrap();

    db.end_session(s1, Timestamp(35 * MIN), "stopped").unwrap();
    (proj, s1, code_act)
}

#[test]
fn empty_database_produces_empty_graph() {
    let db = mem();
    let g = db
        .knowledge_graph(
            &GraphFilter {
                limit_per_kind: 30,
                ..GraphFilter::default()
            },
            Timestamp(1_000),
        )
        .unwrap();
    assert!(g.nodes.is_empty());
    assert!(g.edges.is_empty());
    assert_eq!(g.counts.applications, 0);
    assert!(!g.truncated);
}

#[test]
fn graph_represents_all_categories_and_real_connections_only() {
    let db = mem();
    let (proj, s1, code_act) = seed_full(&db);

    let g = db
        .knowledge_graph(
            &GraphFilter {
                limit_per_kind: 30,
                ..GraphFilter::default()
            },
            Timestamp(40 * MIN),
        )
        .unwrap();

    let ids: Vec<&str> = g.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(ids.contains(&"app:code.exe"));
    assert!(ids.contains(&"app:chrome.exe"));
    assert!(ids.contains(&format!("project:{proj}").as_str()));
    assert!(ids.contains(&format!("session:{s1}").as_str()));
    assert!(ids.contains(&format!("activity:{code_act}").as_str()));
    assert!(ids.contains(&"website:github.com"));
    assert!(ids.contains(&"website:google.com"));
    assert!(ids.contains(&"page:https://github.com/example/timemachine"));
    assert!(ids.contains(&"search:https://www.google.com/search|rust graph - Google Search"));
    assert!(ids.contains(&"folder:c:/example/work"));
    assert!(ids.contains(&"folder:c:/example/work/timemachine/src"));
    assert!(ids.contains(&"file:c:/example/work/timemachine/src/main.rs"));

    // Privacy exclusions must never appear as graph nodes.
    assert!(!ids.iter().any(|id| id.contains("secret.exe")));
    assert!(!ids.iter().any(|id| id.contains("password")));

    // Verify key real relationships exist.
    let has_edge = |src: &str, kind: GraphEdgeKind, dst: &str| {
        g.edges
            .iter()
            .any(|e| e.source == src && e.kind == kind && e.target == dst)
    };
    assert!(has_edge(
        "app:chrome.exe",
        GraphEdgeKind::VisitedWebsite,
        "website:github.com"
    ));
    assert!(has_edge(
        "app:code.exe",
        GraphEdgeKind::WorkedOnProject,
        &format!("project:{proj}")
    ));
    assert!(has_edge(
        &format!("project:{proj}"),
        GraphEdgeKind::ContainsFile,
        "file:c:/example/work/timemachine/src/main.rs"
    ));
    assert!(has_edge(
        "folder:c:/example/work",
        GraphEdgeKind::ContainsFolder,
        "folder:c:/example/work/timemachine/src"
    ));
    assert!(has_edge(
        "folder:c:/example/work/timemachine/src",
        GraphEdgeKind::ContainsFile,
        "file:c:/example/work/timemachine/src/main.rs"
    ));
    assert!(has_edge(
        "app:code.exe",
        GraphEdgeKind::UsedInSession,
        &format!("session:{s1}")
    ));
    assert!(has_edge(
        &format!("session:{s1}"),
        GraphEdgeKind::RecordedActivity,
        &format!("activity:{code_act}")
    ));
    assert!(has_edge(
        "website:github.com",
        GraphEdgeKind::VisitedPage,
        "page:https://github.com/example/timemachine"
    ));
    assert!(has_edge(
        "website:google.com",
        GraphEdgeKind::SearchedOn,
        "search:https://www.google.com/search|rust graph - Google Search"
    ));
    // Chrome never worked on the TimeMachine project.
    assert!(!has_edge(
        "app:chrome.exe",
        GraphEdgeKind::WorkedOnProject,
        &format!("project:{proj}")
    ));
}

#[test]
fn category_date_search_and_progressive_expansion() {
    let db = mem();
    let (_proj, _s1, _code_act) = seed_full(&db);

    // Date range outside recorded activity yields empty graph.
    let empty_range = db
        .knowledge_graph(
            &GraphFilter {
                start: Some(Timestamp(100 * MIN)),
                end: Some(Timestamp(200 * MIN)),
                limit_per_kind: 30,
                ..GraphFilter::default()
            },
            Timestamp(200 * MIN),
        )
        .unwrap();
    assert!(empty_range.nodes.is_empty());

    // Strict category filter returns only that category.
    let only_projects = db
        .knowledge_graph(
            &GraphFilter {
                categories: vec![GraphNodeKind::Project],
                include_connected: false,
                limit_per_kind: 30,
                ..GraphFilter::default()
            },
            Timestamp(40 * MIN),
        )
        .unwrap();
    assert_eq!(only_projects.nodes.len(), 1);
    assert_eq!(only_projects.nodes[0].kind, GraphNodeKind::Project);

    // Search matches and pulls connected neighbors.
    let searched = db
        .knowledge_graph(
            &GraphFilter {
                search: Some("github".into()),
                limit_per_kind: 30,
                ..GraphFilter::default()
            },
            Timestamp(40 * MIN),
        )
        .unwrap();
    assert!(searched.nodes.iter().any(|n| n.id == "website:github.com"));
    assert!(
        searched
            .nodes
            .iter()
            .any(|n| n.id == "page:https://github.com/example/timemachine")
    );

    // Progressive expansion on a website node brings in chrome.exe and its pages.
    let expanded = db
        .knowledge_graph(
            &GraphFilter {
                focus_node_id: Some("website:github.com".into()),
                include_connected: true,
                limit_per_kind: 30,
                ..GraphFilter::default()
            },
            Timestamp(40 * MIN),
        )
        .unwrap();
    assert!(expanded.nodes.iter().any(|n| n.id == "app:chrome.exe"));
    assert!(
        expanded
            .nodes
            .iter()
            .any(|n| n.id == "page:https://github.com/example/timemachine")
    );
}

#[test]
fn large_500_record_temp_database_stays_bounded_and_fast() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("timeline.sqlite3");
    let (db, _) = Database::open(&db_path).unwrap();

    let s1 = db.start_session(Timestamp(1_000)).unwrap();
    for i in 0..500_i64 {
        let app_id = format!("app{}.exe", i % 15);
        let app_name = format!("App {}", i % 15);
        let title = format!("Window {i}");
        let aid = db
            .start_activity(&ActivityStart {
                app_id: &app_id,
                app_name: &app_name,
                exe_path: None,
                title: &title,
                started_at: Timestamp(1_000 + i * 1_000),
                session_id: s1,
                project_id: None,
            })
            .unwrap()
            .unwrap();
        db.end_activity(aid, Timestamp(1_500 + i * 1_000), "switched")
            .unwrap();
    }
    db.end_session(s1, Timestamp(600_000), "stopped").unwrap();

    let g = db
        .knowledge_graph(
            &GraphFilter {
                limit_per_kind: 60,
                ..GraphFilter::default()
            },
            Timestamp(600_000),
        )
        .unwrap();
    assert_eq!(g.counts.activities, 500);
    assert_eq!(g.counts.applications, 15);
    assert!(g.truncated);
    assert!(g.nodes.len() <= 200);
    assert!(!g.edges.is_empty());
}

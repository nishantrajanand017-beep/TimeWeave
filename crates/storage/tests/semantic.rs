//! Semantic index storage: text collection, incremental embedding, lookup,
//! and removal together with the activity it describes.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use dtm_core::time::Timestamp;
use dtm_storage::{ActivityFilter, ActivityStart, Database, NewBrowserEvent, SemanticDoc};

const MIN: i64 = 60_000;

fn activity(db: &Database, session: i64, app: &str, title: &str, start: i64) -> i64 {
    let id = db
        .start_activity(&ActivityStart {
            app_id: app,
            app_name: &format!("{app} name"),
            exe_path: None,
            title,
            started_at: Timestamp(start),
            session_id: session,
            project_id: None,
        })
        .unwrap()
        .unwrap();
    db.end_activity(id, Timestamp(start + MIN), "switched")
        .unwrap();
    id
}

fn page(db: &Database, at: i64, domain: &str, title: &str, activity: i64) {
    db.insert_browser_event(&NewBrowserEvent {
        occurred_at: Timestamp(at),
        kind: "navigation",
        url: "https://example.com/x",
        domain,
        title,
        browser: "chrome",
        session_id: None,
        activity_id: Some(activity),
    })
    .unwrap();
}

fn vector(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn texts(docs: &[SemanticDoc]) -> Vec<&str> {
    let mut t: Vec<&str> = docs.iter().map(|d| d.text.as_str()).collect();
    t.sort_unstable();
    t
}

#[test]
fn distinct_texts_are_collected_once_and_incrementally() {
    let db = Database::open_in_memory().unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    let a = activity(&db, s, "editor.exe", "Plan.md", 0);
    activity(&db, s, "editor.exe", "Plan.md", 2 * MIN); // same text
    activity(&db, s, "player.exe", "", 4 * MIN); // no title: app name only
    page(&db, MIN, "docs.example.com", "Guide", a);
    page(&db, 2 * MIN, "docs.example.com", "", a); // untitled pages are skipped

    assert_eq!(db.sync_semantic_docs(Timestamp(10 * MIN)).unwrap(), 3);
    assert_eq!(db.sync_semantic_docs(Timestamp(11 * MIN)).unwrap(), 0);
    let pending = db.pending_semantic_docs("m", 10).unwrap();
    assert_eq!(
        texts(&pending),
        vec![
            "Guide (docs.example.com)",
            "editor.exe name: Plan.md",
            "player.exe name"
        ]
    );

    // Only newer activity is looked at next time.
    activity(&db, s, "editor.exe", "Notes.md", 6 * MIN);
    assert_eq!(db.sync_semantic_docs(Timestamp(12 * MIN)).unwrap(), 1);
    assert_eq!(db.semantic_counts("m").unwrap().documents, 4);
}

#[test]
fn embeddings_are_stored_per_model_and_only_for_unchanged_texts() {
    let db = Database::open_in_memory().unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    activity(&db, s, "editor.exe", "Plan.md", 0);
    activity(&db, s, "editor.exe", "Notes.md", MIN);
    db.sync_semantic_docs(Timestamp(0)).unwrap();
    let pending = db.pending_semantic_docs("m", 10).unwrap();
    assert_eq!(pending.len(), 2);

    let stale = SemanticDoc {
        text: "something else".into(),
        ..pending[1].clone()
    };
    let stored = db
        .store_embeddings(
            "m",
            &[
                (pending[0].clone(), vector(&[1.0, 0.0]), 2),
                (stale, vector(&[0.0, 1.0]), 2),
            ],
        )
        .unwrap();
    assert_eq!(stored, 1, "a text that changed is not written");
    assert_eq!(db.pending_semantic_docs("m", 10).unwrap().len(), 1);
    assert_eq!(db.pending_semantic_docs("other", 10).unwrap().len(), 2);
    let counts = db.semantic_counts("m").unwrap();
    assert_eq!((counts.documents, counts.embedded), (2, 1));
    let loaded = db.load_embeddings("m").unwrap();
    assert_eq!(loaded, vec![(pending[0].id, vector(&[1.0, 0.0]))]);

    let sig = db.embeddings_signature("m").unwrap();
    db.store_embeddings("m", &[(pending[1].clone(), vector(&[0.0, 1.0]), 2)])
        .unwrap();
    assert_ne!(db.embeddings_signature("m").unwrap(), sig);

    db.store_embeddings("other", &[(pending[1].clone(), vector(&[1.0]), 1)])
        .unwrap();
    assert_eq!(db.clear_other_embeddings("m").unwrap(), 1);
    assert_eq!(db.clear_embeddings(Some("m")).unwrap(), 2);
    assert_eq!(db.semantic_counts("m").unwrap().embedded, 0);
}

#[test]
fn texts_resolve_to_matching_activities_within_the_filter() {
    let db = Database::open_in_memory().unwrap();
    let s1 = db.start_session(Timestamp(0)).unwrap();
    let first = activity(&db, s1, "editor.exe", "Plan.md", 0);
    activity(&db, s1, "viewer.exe", "Plan.md", MIN); // same title, other app
    let browser = activity(&db, s1, "chrome.exe", "Chrome", 2 * MIN);
    page(&db, 2 * MIN, "docs.example.com", "Guide", browser);
    let s2 = db.start_session(Timestamp(100 * MIN)).unwrap();
    let later = activity(&db, s2, "editor.exe", "Plan.md", 100 * MIN);
    db.sync_semantic_docs(Timestamp(0)).unwrap();
    let docs = db.pending_semantic_docs("m", 10).unwrap();
    let id_of = |t: &str| docs.iter().find(|d| d.text == t).unwrap().id;

    let plan = id_of("editor.exe name: Plan.md");
    let all = db
        .semantic_doc_activities(plan, &ActivityFilter::default(), 10)
        .unwrap();
    assert_eq!(
        all.iter().map(|a| a.id).collect::<Vec<_>>(),
        vec![later, first]
    );
    let ranged = db
        .semantic_doc_activities(
            plan,
            &ActivityFilter {
                start: Some(Timestamp(0)),
                end: Some(Timestamp(10 * MIN)),
                text: Some("ignored".into()),
                ..ActivityFilter::default()
            },
            10,
        )
        .unwrap();
    assert_eq!(ranged.iter().map(|a| a.id).collect::<Vec<_>>(), vec![first]);

    let guide = id_of("Guide (docs.example.com)");
    let via_page = db
        .semantic_doc_activities(guide, &ActivityFilter::default(), 10)
        .unwrap();
    assert_eq!(
        via_page.iter().map(|a| a.id).collect::<Vec<_>>(),
        vec![browser]
    );
    assert_eq!(db.semantic_doc(guide).unwrap().unwrap().kind, "page");
}

#[test]
fn deleting_activity_removes_its_texts_and_embeddings() {
    let db = Database::open_in_memory().unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    activity(&db, s, "editor.exe", "Secret plan", 0);
    activity(&db, s, "editor.exe", "Kept", 50 * MIN);
    let browser = activity(&db, s, "chrome.exe", "Chrome", MIN);
    page(&db, MIN, "bank.example.com", "Account", browser);
    db.sync_semantic_docs(Timestamp(0)).unwrap();
    let docs = db.pending_semantic_docs("m", 10).unwrap();
    let items: Vec<_> = docs
        .iter()
        .map(|d| (d.clone(), vector(&[1.0]), 1))
        .collect();
    db.store_embeddings("m", &items).unwrap();
    assert_eq!(db.semantic_counts("m").unwrap().embedded, 4);

    db.delete_range(Timestamp(0), Timestamp(10 * MIN)).unwrap();
    let left = db.semantic_counts("m").unwrap();
    assert_eq!((left.documents, left.embedded), (1, 1));
    assert_eq!(db.load_embeddings("m").unwrap().len(), 1);

    // New activity after deletion is collected again from the start.
    let s2 = db.start_session(Timestamp(60 * MIN)).unwrap();
    activity(&db, s2, "editor.exe", "Secret plan", 60 * MIN);
    assert_eq!(db.sync_semantic_docs(Timestamp(0)).unwrap(), 1);

    db.delete_all_activity().unwrap();
    let none = db.semantic_counts("m").unwrap();
    assert_eq!((none.documents, none.embedded), (0, 0));
    assert_eq!(db.count_rows_for_tests("embeddings").unwrap(), 0);
}

#[test]
fn any_word_matching() {
    let db = Database::open_in_memory().unwrap();
    let s = db.start_session(Timestamp(0)).unwrap();
    activity(&db, s, "editor.exe", "Invoice draft", 0);
    activity(&db, s, "editor.exe", "Holiday photos", MIN);
    let query = |any_word| {
        db.query_activities(
            &ActivityFilter {
                text: Some("invoice holiday".into()),
                any_word,
                ..ActivityFilter::default()
            },
            dtm_storage::SortOrder::OldestFirst,
            None,
            10,
        )
        .unwrap()
        .items
        .len()
    };
    assert_eq!(query(false), 0);
    assert_eq!(query(true), 2);
}

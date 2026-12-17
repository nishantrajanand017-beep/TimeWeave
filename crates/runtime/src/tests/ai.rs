//! Local AI through the runtime, with a deterministic fake model: settings,
//! indexing, hybrid search, grounded summaries and questions, deletion.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use dtm_ai::{ChatMessage, ModelBackend, ModelInfo};

use super::*;

/// Bag-of-words "embeddings" with a few synonyms, so meaning-based matches
/// are predictable; chat returns a fixed reply.
#[derive(Debug, Default)]
struct FakeModels {
    reply: Mutex<String>,
    chats: AtomicUsize,
    last_prompt: Mutex<String>,
    fail_embed: AtomicBool,
}

const DIMS: usize = 64;

fn bag(text: &str) -> Vec<f32> {
    let text = text
        .trim_start_matches("search_query: ")
        .trim_start_matches("search_document: ");
    let mut v = vec![0.0; DIMS];
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        let w = word.to_lowercase();
        let w = match w.as_str() {
            "finance" | "finances" | "money" | "spending" => "budget".to_owned(),
            "documentation" => "docs".to_owned(),
            _ => w,
        };
        if w.len() < 3
            || ["exe", "fixture", "what", "did", "about", "which", "the"].contains(&w.as_str())
        {
            continue;
        }
        let h = w
            .bytes()
            .fold(7usize, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
        v[h % DIMS] += 1.0;
    }
    v
}

impl ModelBackend for FakeModels {
    fn version(&self) -> CoreResult<String> {
        Ok("fake".into())
    }
    fn models(&self) -> CoreResult<Vec<ModelInfo>> {
        Ok(vec![
            ModelInfo {
                name: "fake-chat:latest".into(),
                size_bytes: 1,
                family: None,
                parameter_size: None,
                embedding: false,
            },
            ModelInfo {
                name: "fake-embed:latest".into(),
                size_bytes: 1,
                family: None,
                parameter_size: None,
                embedding: true,
            },
        ])
    }
    fn embed(&self, _model: &str, inputs: &[String]) -> CoreResult<Vec<Vec<f32>>> {
        if self.fail_embed.load(Ordering::SeqCst) {
            return Err(CoreError::AiUnavailable("fake model is down".into()));
        }
        Ok(inputs.iter().map(|t| bag(t)).collect())
    }
    fn chat(
        &self,
        _model: &str,
        messages: &[ChatMessage],
        format: Option<&serde_json::Value>,
    ) -> CoreResult<String> {
        assert!(format.is_some(), "replies must use a fixed JSON shape");
        self.chats.fetch_add(1, Ordering::SeqCst);
        *self.last_prompt.lock().unwrap() = messages
            .iter()
            .map(|m| m.content.clone())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(self.reply.lock().unwrap().clone())
    }
}

fn on() -> AiSettings {
    AiSettings {
        enabled: true,
        embedding_model: "fake-embed".into(),
        language_model: "fake-chat".into(),
        ..AiSettings::default()
    }
}

fn setup() -> (Env, Runtime, Arc<FakeModels>, Vec<ActivityRecord>) {
    let env = Env::new();
    let rt = env.runtime();
    let rows = record_three_windows(&env, &rt);
    rt.stop_capture().unwrap();
    let fake = Arc::new(FakeModels::default());
    rt.set_ai_backend_for_tests(fake.clone());
    (env, rt, fake, rows)
}

fn today(rt: &Runtime) -> ActivityQuery {
    let first = rt
        .recent_activities(100)
        .unwrap()
        .last()
        .unwrap()
        .started_at
        .0;
    ActivityQuery {
        start: Some(first - 60_000),
        end: Some(Timestamp::now().0 + 60_000),
        ..ActivityQuery::default()
    }
}

fn indexed(rt: &Runtime) -> bool {
    let s = rt.ai_status();
    s.index.documents == 3 && s.index.embedded == 3
}

#[test]
fn ai_is_off_by_default_and_settings_are_validated_and_persisted() {
    let env = Env::new();
    let rt = env.runtime();
    let fake = Arc::new(FakeModels::default());
    rt.set_ai_backend_for_tests(fake);
    let status = rt.ai_status();
    assert!(!status.settings.enabled);
    assert!(status.running && status.models.len() == 2);
    assert!(
        !status.language_ready,
        "default model is not installed in the fake"
    );

    let remote = AiSettings {
        endpoint: "http://192.168.1.20:11434".into(),
        ..on()
    };
    assert_eq!(code(rt.set_ai_settings(&remote)), ErrorCode::PrivacyBlocked);
    let bad = AiSettings {
        language_model: "x y".into(),
        ..on()
    };
    assert_eq!(code(rt.set_ai_settings(&bad)), ErrorCode::InvalidInput);

    // Turning on with missing models picks installed ones.
    let status = rt
        .set_ai_settings(&AiSettings {
            enabled: true,
            ..AiSettings::default()
        })
        .unwrap();
    assert_eq!(status.settings.embedding_model, "fake-embed:latest");
    assert_eq!(status.settings.language_model, "fake-chat:latest");
    assert!(status.embedding_ready && status.language_ready);

    rt.set_ai_settings(&AiSettings {
        enabled: false,
        ..status.settings
    })
    .unwrap();
    rt.shutdown();
    drop(rt);
    let again = env.runtime();
    let s = again.ai_settings();
    assert!(!s.enabled);
    assert_eq!(s.language_model, "fake-chat:latest");
}

#[test]
fn indexing_and_hybrid_search_find_by_words_and_by_meaning() {
    let (_env, rt, fake, rows) = setup();

    // Off: keyword matches only.
    let q = |text: &str| HybridQuery {
        text: text.into(),
        ..HybridQuery::default()
    };
    let r = rt.hybrid_search(&q("quarterly")).unwrap();
    assert_eq!(r.semantic, SemanticUse::Off);
    assert_eq!(r.hits.len(), 1);
    assert!(r.hits[0].keyword && r.hits[0].similarity.is_none());
    assert!(rt.hybrid_search(&q("finance")).unwrap().hits.is_empty());

    rt.set_ai_settings(&on()).unwrap();
    assert!(wait_for(|| indexed(&rt)), "{:?}", rt.ai_status().index);

    // "finance" shares no word with "Budget notes" but means the same here.
    let r = rt.hybrid_search(&q("finance")).unwrap();
    assert_eq!(r.semantic, SemanticUse::Used);
    assert_eq!(r.hits[0].activity.id, rows[2].id);
    assert!(!r.hits[0].keyword);
    assert!(r.hits[0].similarity.unwrap() > 0.5);
    assert_eq!(
        r.hits[0].matched_text.as_deref(),
        Some("editor.exe (fixture): Budget notes")
    );
    // Words and meaning together rank first.
    let r = rt.hybrid_search(&q("quarterly report")).unwrap();
    assert_eq!(r.hits[0].activity.id, rows[0].id);
    assert!(r.hits[0].keyword && r.hits[0].similarity.is_some());

    // Filters apply to meaning matches too.
    let browser_only = HybridQuery {
        filter: ActivityQuery {
            app_id: Some("browser.exe".into()),
            ..ActivityQuery::default()
        },
        ..q("finance")
    };
    assert!(rt.hybrid_search(&browser_only).unwrap().hits.is_empty());

    // Model down: keyword results with a notice.
    fake.fail_embed.store(true, Ordering::SeqCst);
    let r = rt.hybrid_search(&q("quarterly")).unwrap();
    assert_eq!(r.semantic, SemanticUse::Unavailable);
    assert!(r.notice.unwrap().contains("fake model is down"));
    assert_eq!(r.hits.len(), 1);

    // Validation.
    assert_eq!(code(rt.hybrid_search(&q("   "))), ErrorCode::InvalidInput);
    let with_text = HybridQuery {
        filter: ActivityQuery {
            text: Some("x".into()),
            ..ActivityQuery::default()
        },
        ..q("x")
    };
    assert_eq!(code(rt.hybrid_search(&with_text)), ErrorCode::InvalidInput);
    let too_many = HybridQuery {
        limit: Some(1_000),
        ..q("x")
    };
    assert_eq!(code(rt.hybrid_search(&too_many)), ErrorCode::InvalidInput);
    rt.shutdown();
}

#[test]
fn summaries_are_grounded_in_stored_records() {
    let (_env, rt, fake, _rows) = setup();
    let request = SummaryRequest {
        filter: today(&rt),
        label: "Today".into(),
        utc_offset_minutes: 330,
    };

    // Without AI: computed facts and records, no model text.
    let r = rt.summarize(&request).unwrap();
    assert!(r.ai_error.unwrap().contains("turned off"));
    assert!(r.points.is_empty());
    assert!(
        r.facts
            .iter()
            .any(|f| f.starts_with("Measured active time"))
    );
    assert!(r.facts.iter().any(|f| f == "Activities: 3 in 1 sessions"));
    assert_eq!(r.references.len(), 3);
    assert!(r.references.iter().all(|x| x.activity_id.is_some()));
    assert_eq!(fake.chats.load(Ordering::SeqCst), 0);

    rt.set_ai_settings(&on()).unwrap();
    *fake.reply.lock().unwrap() = r#"{"points":["Most of the time went to the Quarterly report in editor.exe (fixture).","You also played chess for an hour."]}"#.into();
    let r = rt.summarize(&request).unwrap();
    assert_eq!(r.model.as_deref(), Some("fake-chat"));
    assert_eq!(r.points.len(), 2);
    let quarterly = r
        .references
        .iter()
        .position(|x| x.title == "Quarterly report")
        .unwrap();
    assert_eq!(r.points[0].sources, vec![quarterly]);
    assert!(r.points[0].supported);
    assert!(!r.points[1].supported, "chess is not in the records");
    assert_eq!(r.warnings.len(), 1);
    let prompt = fake.last_prompt.lock().unwrap().clone();
    assert!(prompt.contains("R1 | ") && prompt.contains("Budget notes"));
    assert!(prompt.contains("Never invent"));

    // Validation.
    let no_range = SummaryRequest {
        filter: ActivityQuery::default(),
        ..request.clone()
    };
    assert_eq!(code(rt.summarize(&no_range)), ErrorCode::InvalidInput);
    let bad_offset = SummaryRequest {
        utc_offset_minutes: 2_000,
        ..request
    };
    assert_eq!(code(rt.summarize(&bad_offset)), ErrorCode::InvalidInput);
    rt.shutdown();
}

#[test]
fn questions_are_answered_from_found_records_or_not_at_all() {
    let (_env, rt, fake, _rows) = setup();
    rt.set_ai_settings(&on()).unwrap();
    assert!(wait_for(|| indexed(&rt)));
    let ask = |question: &str| MemoryRequest {
        question: question.into(),
        filter: today(&rt),
        label: "Today".into(),
        utc_offset_minutes: 0,
        history: vec![MemoryTurn {
            question: "earlier question".into(),
            answer: "earlier answer".into(),
        }],
    };

    *fake.reply.lock().unwrap() =
        r#"{"found":true,"answer":"You worked on Budget notes in editor.exe (fixture)."}"#.into();
    let r = rt
        .ask_memory(&ask("What did I do about my finances?"))
        .unwrap();
    assert_eq!(r.semantic, Some(SemanticUse::Used));
    assert!(!r.not_found);
    let budget = r
        .references
        .iter()
        .position(|x| x.title == "Budget notes")
        .expect("found by meaning");
    assert_eq!(r.points[0].sources, vec![budget]);
    assert!(fake.last_prompt.lock().unwrap().contains("earlier answer"));

    // The model says the records do not answer it.
    *fake.reply.lock().unwrap() = r#"{"found":false,"answer":"No games."}"#.into();
    let r = rt.ask_memory(&ask("Which docs page did I read?")).unwrap();
    assert!(r.not_found);
    assert_eq!(r.points[0].text, dtm_ai::prompt::NOT_FOUND);

    // Nothing relevant retrieved: answered without asking the model.
    let before = fake.chats.load(Ordering::SeqCst);
    let r = rt.ask_memory(&ask("zebra")).unwrap();
    assert!(r.not_found && r.references.is_empty());
    assert_eq!(fake.chats.load(Ordering::SeqCst), before);

    assert_eq!(code(rt.ask_memory(&ask("  "))), ErrorCode::InvalidInput);
    let no_range = MemoryRequest {
        filter: ActivityQuery::default(),
        ..ask("x")
    };
    assert_eq!(code(rt.ask_memory(&no_range)), ErrorCode::InvalidInput);
    rt.shutdown();
}

#[test]
fn deleting_activity_removes_it_from_the_semantic_index() {
    let (_env, rt, _fake, _rows) = setup();
    rt.set_ai_settings(&on()).unwrap();
    assert!(wait_for(|| indexed(&rt)));
    let q = HybridQuery {
        text: "finance".into(),
        ..HybridQuery::default()
    };
    assert_eq!(rt.hybrid_search(&q).unwrap().hits.len(), 1);

    rt.delete_all_activity(DELETE_ALL_CONFIRMATION).unwrap();
    let s = rt.ai_status();
    assert_eq!((s.index.documents, s.index.embedded), (0, 0));
    assert!(rt.hybrid_search(&q).unwrap().hits.is_empty());

    // Rebuilding with nothing recorded is harmless.
    rt.rebuild_ai_index().unwrap();
    rt.shutdown();
}

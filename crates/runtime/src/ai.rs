//! Local AI: settings, Ollama status, background indexing, hybrid search,
//! grounded summaries and questions ("digital memory").
//!
//! Rules this module keeps:
//!
//! - Off until the user turns it on. Only the local Ollama endpoint is ever
//!   contacted (`dtm_ai` refuses anything else); there is no fallback to any
//!   other service.
//! - Never holds the database lock while waiting for the model.
//! - Facts (durations, counts) are computed here from stored records; the
//!   model only phrases them. Every statement is checked against the records
//!   it was given (`dtm_ai::prompt`), and the records are returned so the UI
//!   can show and open them.
//! - Without Ollama everything still works: search falls back to keywords,
//!   summaries show the computed facts and records.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dtm_ai::ollama::{find_installation, same_model};
use dtm_ai::prompt::{self, Verified};
use dtm_ai::{ChatMessage, Endpoint, ModelBackend, ModelInfo, OllamaClient, vector};
use dtm_core::error::{CoreError, CoreResult};
use dtm_core::records::ActivityRecord;
use dtm_core::time::Timestamp;
use dtm_core::validation;
use dtm_storage::{ActivityFilter, Database, SemanticDoc, SortOrder};
use serde::{Deserialize, Serialize};

use crate::signal::Signal;
use crate::timeline::ActivityQuery;
use crate::{Runtime, lock};

const SETTINGS_KEY: &str = "ai.settings";
/// Texts embedded per request.
const BATCH: u32 = 32;
const IDLE_WAIT: Duration = Duration::from_secs(30);
const ERROR_WAIT: Duration = Duration::from_secs(60);
const MAX_QUESTION_CHARS: usize = 500;
const MAX_LABEL_CHARS: usize = 120;
const MAX_HISTORY: usize = 3;
/// Records given to the model at most.
const MAX_RECORDS: usize = 30;
/// Web pages given to the model in a summary at most.
const MAX_PAGES: usize = 10;
/// Activities read for one summary at most.
const MAX_ACTIVITIES: u32 = 5_000;
/// Texts taken from the semantic index per query at most.
const SEMANTIC_DOCS: usize = 40;
/// Activities per matching text.
const PER_DOC: u32 = 5;
/// Similarity floor for semantic matches (unit vectors, cosine).
const MIN_SIMILARITY: f32 = 0.45;
/// Matches more than this far below the best one are dropped.
const SIMILARITY_SPREAD: f32 = 0.15;
const MAX_SEARCH_HITS: i64 = 100;
const KEYWORD_CANDIDATES: u32 = 200;

/// Stored AI settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AiSettings {
    pub enabled: bool,
    pub endpoint: String,
    pub embedding_model: String,
    pub language_model: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        let c = dtm_ai::AiConfig::default();
        Self {
            enabled: false,
            endpoint: c.endpoint,
            embedding_model: c.embedding_model,
            language_model: c.language_model,
        }
    }
}

fn valid_model(field: &'static str, name: &str) -> CoreResult<String> {
    let name = validation::bounded_text(field, name, 200)?
        .trim()
        .to_owned();
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/-+".contains(c));
    if ok {
        Ok(name)
    } else {
        Err(CoreError::invalid(field, "not a valid model name"))
    }
}

impl AiSettings {
    fn validate(&self) -> CoreResult<Self> {
        let endpoint = Endpoint::parse(self.endpoint.trim())?;
        Ok(Self {
            enabled: self.enabled,
            endpoint: endpoint.url().to_owned(),
            embedding_model: valid_model("embedding_model", &self.embedding_model)?,
            language_model: valid_model("language_model", &self.language_model)?,
        })
    }
}

/// Progress of the semantic index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct IndexProgress {
    /// Distinct searchable texts collected from activity and pages.
    pub documents: i64,
    /// Texts with an embedding for the chosen model.
    pub embedded: i64,
    /// The indexer is processing texts right now.
    pub working: bool,
    pub last_error: Option<String>,
}

/// What the Settings and Memory screens show.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent yes/no facts shown to the user"
)]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiStatus {
    pub settings: AiSettings,
    /// Ollama's program was found on this computer.
    pub installed: bool,
    /// The Ollama server answered.
    pub running: bool,
    pub version: Option<String>,
    /// Why the server could not be used.
    pub error: Option<String>,
    pub models: Vec<ModelInfo>,
    pub embedding_ready: bool,
    pub language_ready: bool,
    pub index: IndexProgress,
}

/// Creates a model backend for an endpoint (tests substitute a fake).
pub type BackendFactory = Arc<dyn Fn(&str) -> CoreResult<Arc<dyn ModelBackend>> + Send + Sync>;

fn ollama_factory() -> BackendFactory {
    Arc::new(|url| Ok(Arc::new(OllamaClient::new(url)?) as Arc<dyn ModelBackend>))
}

/// Stored vectors of one model: (text id, unit vector).
type Vectors = Arc<Vec<(i64, Vec<f32>)>>;

struct VectorCache {
    model: String,
    signature: (i64, i64),
    entries: Vectors,
}

/// AI state held by the runtime.
pub(crate) struct Ai {
    settings: Mutex<AiSettings>,
    factory: Mutex<BackendFactory>,
    /// Signal of the running indexer, if any. The thread is not joined: a
    /// slow model must never delay closing the app; a stopped indexer
    /// discards its current batch.
    indexer: Mutex<Option<Arc<Signal>>>,
    progress: Arc<Mutex<IndexProgress>>,
    cache: Mutex<Option<VectorCache>>,
}

impl std::fmt::Debug for Ai {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ai")
            .field("settings", &*lock(&self.settings))
            .finish_non_exhaustive()
    }
}

impl Ai {
    pub(crate) fn load(db: &Database) -> CoreResult<Self> {
        let settings = db
            .setting_json(SETTINGS_KEY)?
            .and_then(|v| serde_json::from_value::<AiSettings>(v).ok())
            .and_then(|s| s.validate().ok())
            .unwrap_or_default();
        Ok(Self {
            settings: Mutex::new(settings),
            factory: Mutex::new(ollama_factory()),
            indexer: Mutex::new(None),
            progress: Arc::new(Mutex::new(IndexProgress::default())),
            cache: Mutex::new(None),
        })
    }

    fn backend(&self, endpoint: &str) -> CoreResult<Arc<dyn ModelBackend>> {
        let factory = Arc::clone(&lock(&self.factory));
        factory(endpoint)
    }

    pub(crate) fn reset_cache(&self) {
        *lock(&self.cache) = None;
    }

    pub(crate) fn stop_indexer(&self) {
        if let Some(signal) = lock(&self.indexer).take() {
            signal.stop();
        }
        lock(&self.progress).working = false;
    }

    /// (Re)start the indexer if AI is on; stop it otherwise.
    pub(crate) fn restart_indexer(&self, db: &Arc<Mutex<Database>>) {
        self.stop_indexer();
        let settings = lock(&self.settings).clone();
        if !settings.enabled {
            return;
        }
        let backend = match self.backend(&settings.endpoint) {
            Ok(b) => b,
            Err(e) => {
                lock(&self.progress).last_error = Some(e.to_string());
                return;
            }
        };
        let signal = Arc::new(Signal::default());
        *lock(&self.indexer) = Some(Arc::clone(&signal));
        let db = Arc::clone(db);
        let progress = Arc::clone(&self.progress);
        let model = settings.embedding_model;
        let spawned = std::thread::Builder::new()
            .name("dtm-ai-indexer".into())
            .spawn(move || run_indexer(&db, backend.as_ref(), &model, &progress, &signal));
        if let Err(e) = spawned {
            lock(&self.progress).last_error = Some(format!("could not start indexing: {e}"));
        }
    }

    fn kick(&self) {
        if let Some(signal) = lock(&self.indexer).as_ref() {
            signal.kick();
        }
    }
}

/// Text prefixes some embedding models expect (document, query).
fn prefixes(model: &str) -> (&'static str, &'static str) {
    let m = model.to_ascii_lowercase();
    if m.contains("nomic-embed") {
        ("search_document: ", "search_query: ")
    } else if m.contains("mxbai-embed") {
        (
            "",
            "Represent this sentence for searching relevant passages: ",
        )
    } else {
        ("", "")
    }
}

fn embed_one(backend: &dyn ModelBackend, model: &str, text: &str) -> CoreResult<Vec<f32>> {
    let (_, query_prefix) = prefixes(model);
    let mut v = backend
        .embed(model, &[format!("{query_prefix}{text}")])?
        .pop()
        .ok_or_else(|| CoreError::AiUnavailable("no embedding returned".into()))?;
    vector::normalize(&mut v);
    Ok(v)
}

/// One indexing step: collect new texts, embed one batch, store it.
/// Returns how many texts were embedded.
fn index_step(
    db: &Mutex<Database>,
    backend: &dyn ModelBackend,
    model: &str,
    progress: &Mutex<IndexProgress>,
    signal: &Signal,
) -> CoreResult<usize> {
    let batch = {
        let db = lock(db);
        db.sync_semantic_docs(Timestamp::now())?;
        let counts = db.semantic_counts(model)?;
        {
            let mut p = lock(progress);
            p.documents = counts.documents;
            p.embedded = counts.embedded;
        }
        db.pending_semantic_docs(model, BATCH)?
    };
    if batch.is_empty() {
        return Ok(0);
    }
    lock(progress).working = true;
    let (doc_prefix, _) = prefixes(model);
    let inputs: Vec<String> = batch
        .iter()
        .map(|d| format!("{doc_prefix}{}", prompt::clip(&d.text, 1_000)))
        .collect();
    let vectors = backend.embed(model, &inputs)?;
    if signal.stopped() {
        return Ok(0);
    }
    let items: Vec<(SemanticDoc, Vec<u8>, usize)> = batch
        .into_iter()
        .zip(vectors)
        .map(|(doc, mut v)| {
            vector::normalize(&mut v);
            let dims = v.len();
            (doc, vector::encode(&v), dims)
        })
        .collect();
    let db = lock(db);
    let stored = db.store_embeddings(model, &items)?;
    let counts = db.semantic_counts(model)?;
    let mut p = lock(progress);
    p.documents = counts.documents;
    p.embedded = counts.embedded;
    Ok(stored.max(1))
}

fn run_indexer(
    db: &Mutex<Database>,
    backend: &dyn ModelBackend,
    model: &str,
    progress: &Mutex<IndexProgress>,
    signal: &Signal,
) {
    loop {
        if signal.stopped() {
            break;
        }
        let wait = match index_step(db, backend, model, progress, signal) {
            Ok(0) => {
                let mut p = lock(progress);
                p.working = false;
                p.last_error = None;
                IDLE_WAIT
            }
            Ok(_) => {
                lock(progress).last_error = None;
                Duration::from_millis(10)
            }
            Err(e) => {
                let mut p = lock(progress);
                if p.last_error.is_none() {
                    dtm_core::diag::failure("ai", "indexing failed; retrying", &e);
                }
                p.working = false;
                p.last_error = Some(e.to_string());
                ERROR_WAIT
            }
        };
        if signal.wait(wait) {
            break;
        }
    }
    lock(progress).working = false;
}

// ---- search ---------------------------------------------------------------

/// A search request (keywords + meaning).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HybridQuery {
    pub text: String,
    /// Range and filters; its `text` must be empty.
    pub filter: ActivityQuery,
    pub limit: Option<i64>,
}

/// Whether meaning-based matching took part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticUse {
    /// Results include matches by meaning.
    Used,
    /// Local AI is turned off.
    Off,
    /// Local AI is on but could not be used (reason in `notice`).
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchHit {
    pub activity: ActivityRecord,
    /// Matched the words typed.
    pub keyword: bool,
    /// Similarity of meaning (0–1), when matched that way.
    pub similarity: Option<f32>,
    /// The text that matched by meaning (e.g. a page title).
    pub matched_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HybridResult {
    pub hits: Vec<SearchHit>,
    pub semantic: SemanticUse,
    pub notice: Option<String>,
    pub took_ms: u64,
}

fn elapsed_ms(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Words that carry no meaning for keyword matching of questions.
const QUESTION_STOPWORDS: &[&str] = &[
    "a",
    "an",
    "the",
    "i",
    "me",
    "my",
    "we",
    "you",
    "what",
    "when",
    "where",
    "which",
    "who",
    "how",
    "did",
    "do",
    "does",
    "was",
    "were",
    "is",
    "are",
    "am",
    "on",
    "in",
    "at",
    "to",
    "of",
    "for",
    "with",
    "about",
    "and",
    "or",
    "it",
    "that",
    "this",
    "last",
    "time",
    "long",
    "much",
    "many",
    "work",
    "working",
    "worked",
    "use",
    "used",
    "using",
    "spend",
    "spent",
    "any",
    "ago",
    "yesterday",
    "today",
    "week",
    "month",
    "day",
    "morning",
    "afternoon",
    "evening",
    "have",
    "has",
    "had",
    "been",
    "be",
    "there",
    "show",
    "find",
    "tell",
    "open",
    "opened",
    "look",
    "looked",
    "at",
    "between",
    "from",
    "after",
    "before",
    "during",
    "so",
    "far",
];

fn question_keywords(question: &str) -> String {
    question
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .filter(|w| !QUESTION_STOPWORDS.contains(&w.to_lowercase().as_str()))
        .collect::<Vec<_>>()
        .join(" ")
}

struct Candidate {
    activity: ActivityRecord,
    keyword_rank: Option<usize>,
    semantic_rank: Option<usize>,
    similarity: Option<f32>,
    matched_text: Option<String>,
}

impl Runtime {
    fn ai_settings_snapshot(&self) -> AiSettings {
        lock(&self.ai.settings).clone()
    }

    /// Stored vectors of `model`, cached until they change.
    fn vectors(&self, model: &str) -> CoreResult<Vectors> {
        let db = lock(&self.db);
        let signature = db.embeddings_signature(model)?;
        let mut cache = lock(&self.ai.cache);
        if let Some(c) = cache.as_ref()
            && c.model == model
            && c.signature == signature
        {
            return Ok(Arc::clone(&c.entries));
        }
        let entries: Vec<(i64, Vec<f32>)> = db
            .load_embeddings(model)?
            .into_iter()
            .filter_map(|(id, bytes)| vector::decode(&bytes).map(|v| (id, v)))
            .collect();
        let entries = Arc::new(entries);
        *cache = Some(VectorCache {
            model: model.to_owned(),
            signature,
            entries: Arc::clone(&entries),
        });
        Ok(entries)
    }

    /// Texts most similar in meaning to `text`, best first.
    fn semantic_matches(
        &self,
        backend: &dyn ModelBackend,
        model: &str,
        text: &str,
    ) -> CoreResult<Vec<(i64, f32)>> {
        let query = embed_one(backend, model, text)?;
        let vectors = self.vectors(model)?;
        let mut scored: Vec<(i64, f32)> = vectors
            .iter()
            .map(|(id, v)| (*id, vector::dot(&query, v)))
            .filter(|(_, s)| *s >= MIN_SIMILARITY)
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        let best = scored.first().map_or(0.0, |s| s.1);
        scored.retain(|(_, s)| *s >= best - SIMILARITY_SPREAD);
        scored.truncate(SEMANTIC_DOCS);
        Ok(scored)
    }

    /// Add activities described by texts that matched by meaning.
    fn merge_semantic(
        &self,
        found_docs: &[(i64, f32)],
        filter: &ActivityFilter,
        candidates: &mut Vec<Candidate>,
        index_of: &mut HashMap<i64, usize>,
    ) -> CoreResult<()> {
        let mut rank = 0;
        for &(doc_id, similarity) in found_docs {
            let (doc, activities) = {
                let db = lock(&self.db);
                (
                    db.semantic_doc(doc_id)?,
                    db.semantic_doc_activities(doc_id, filter, PER_DOC)?,
                )
            };
            let text = doc.map(|d| d.text);
            for activity in activities {
                if let Some(&i) = index_of.get(&activity.id) {
                    let c = &mut candidates[i];
                    if c.semantic_rank.is_none() {
                        c.semantic_rank = Some(rank);
                        c.similarity = Some(similarity);
                        c.matched_text.clone_from(&text);
                    }
                } else {
                    index_of.insert(activity.id, candidates.len());
                    candidates.push(Candidate {
                        activity,
                        keyword_rank: None,
                        semantic_rank: Some(rank),
                        similarity: Some(similarity),
                        matched_text: text.clone(),
                    });
                }
                rank += 1;
            }
        }
        Ok(())
    }

    /// Keyword + meaning search with reciprocal-rank fusion.
    fn retrieve(
        &self,
        text: &str,
        keyword_text: &str,
        any_word: bool,
        filter: &ActivityFilter,
        limit: usize,
    ) -> CoreResult<(Vec<SearchHit>, SemanticUse, Option<String>)> {
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut index_of: HashMap<i64, usize> = HashMap::new();

        if !keyword_text.trim().is_empty() {
            let keyword_filter = ActivityFilter {
                text: Some(keyword_text.to_owned()),
                any_word,
                ..filter.clone()
            };
            let page = lock(&self.db).query_activities(
                &keyword_filter,
                SortOrder::NewestFirst,
                None,
                KEYWORD_CANDIDATES,
            )?;
            for (rank, activity) in page.items.into_iter().enumerate() {
                index_of.insert(activity.id, candidates.len());
                candidates.push(Candidate {
                    activity,
                    keyword_rank: Some(rank),
                    semantic_rank: None,
                    similarity: None,
                    matched_text: None,
                });
            }
        }

        let settings = self.ai_settings_snapshot();
        let (semantic, notice) = if settings.enabled {
            let result = self.ai.backend(&settings.endpoint).and_then(|backend| {
                self.semantic_matches(backend.as_ref(), &settings.embedding_model, text)
            });
            match result {
                Ok(found_docs) => {
                    self.merge_semantic(&found_docs, filter, &mut candidates, &mut index_of)?;
                    let progress = lock(&self.ai.progress).clone();
                    let notice = (progress.documents > progress.embedded).then(|| {
                        format!(
                            "Meaning search covers {} of {} texts so far; indexing continues in \
                             the background.",
                            progress.embedded, progress.documents
                        )
                    });
                    (SemanticUse::Used, notice)
                }
                Err(e) => (
                    SemanticUse::Unavailable,
                    Some(format!(
                        "Matching by meaning is unavailable ({e}). Showing keyword matches only."
                    )),
                ),
            }
        } else {
            (SemanticUse::Off, None)
        };

        let score = |c: &Candidate| {
            let rrf = |r: Option<usize>| {
                r.map_or(0.0, |r| {
                    1.0 / (60.0 + f64::from(u32::try_from(r).unwrap_or(u32::MAX)))
                })
            };
            rrf(c.keyword_rank) + rrf(c.semantic_rank)
        };
        candidates.sort_by(|a, b| {
            score(b)
                .total_cmp(&score(a))
                .then(b.activity.started_at.cmp(&a.activity.started_at))
        });
        candidates.truncate(limit);
        let hits = candidates
            .into_iter()
            .map(|c| SearchHit {
                keyword: c.keyword_rank.is_some(),
                similarity: c.similarity,
                matched_text: c.matched_text,
                activity: c.activity,
            })
            .collect();
        Ok((hits, semantic, notice))
    }

    /// Search by keywords and (when local AI is on) by meaning.
    pub fn hybrid_search(&self, query: &HybridQuery) -> CoreResult<HybridResult> {
        let started = Instant::now();
        let text = validation::bounded_text("text", query.text.trim(), 200)?;
        if text.is_empty() {
            return Err(CoreError::invalid("text", "type something to search for"));
        }
        if query.filter.text.as_deref().is_some_and(|t| !t.is_empty()) {
            return Err(CoreError::invalid(
                "filter",
                "put the search words in `text`",
            ));
        }
        let filter = query.filter.validate()?;
        let limit = validation::in_range("limit", query.limit.unwrap_or(50), 1, MAX_SEARCH_HITS)?;
        let limit = usize::try_from(limit).unwrap_or(50);
        let (hits, semantic, notice) = self.retrieve(&text, &text, false, &filter, limit)?;
        Ok(HybridResult {
            hits,
            semantic,
            notice,
            took_ms: elapsed_ms(started),
        })
    }
}

// ---- grounded summaries and answers ---------------------------------------

/// A record given to the model, which the UI can open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reference {
    /// `activity` or `page`.
    pub kind: String,
    /// Most recent matching activity (open it on the timeline).
    pub activity_id: Option<i64>,
    /// When `activity_id` started (or the latest page visit): the day to open.
    pub open_at: Timestamp,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub app_name: String,
    pub title: String,
    /// Measured time (activities) — `0` for pages.
    pub duration_ms: i64,
    /// Activities or page visits grouped into this record.
    pub count: i64,
    /// The line the model saw.
    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiPoint {
    pub text: String,
    /// Indexes into `references`.
    pub sources: Vec<usize>,
    /// Matches a record or a computed fact.
    pub supported: bool,
}

/// A summary or an answer, with everything it is based on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GroundedReply {
    pub label: String,
    /// Computed by the app from stored records.
    pub facts: Vec<String>,
    pub references: Vec<Reference>,
    /// Written by the local model and checked against `references`.
    pub points: Vec<AiPoint>,
    pub not_found: bool,
    pub warnings: Vec<String>,
    /// Model that wrote `points`.
    pub model: Option<String>,
    /// Why the local model was not used (facts and records are still shown).
    pub ai_error: Option<String>,
    /// For questions: whether matching by meaning took part in finding records.
    pub semantic: Option<SemanticUse>,
    pub took_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SummaryRequest {
    /// Range (required) and filters.
    pub filter: ActivityQuery,
    /// What is summarized, as shown to the user ("Tue 15 Dec 2026").
    pub label: String,
    /// Minutes east of UTC for formatting times.
    pub utc_offset_minutes: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryTurn {
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryRequest {
    pub question: String,
    /// Range searched (required) and filters.
    pub filter: ActivityQuery,
    /// The range as shown to the user ("Last 30 days").
    pub label: String,
    pub utc_offset_minutes: i32,
    /// Earlier turns of this conversation (most recent last).
    pub history: Vec<MemoryTurn>,
}

fn valid_offset(minutes: i32) -> CoreResult<i32> {
    if (-14 * 60..=14 * 60).contains(&minutes) {
        Ok(minutes)
    } else {
        Err(CoreError::invalid("utc_offset_minutes", "out of range"))
    }
}

fn required_range(filter: &ActivityFilter) -> CoreResult<(Timestamp, Timestamp)> {
    match (filter.start, filter.end) {
        (Some(s), Some(e)) => Ok((s, e)),
        _ => Err(CoreError::invalid("filter", "choose a time range")),
    }
}

/// Grouping key: same application and title.
#[derive(Debug)]
struct Group {
    app_name: String,
    title: String,
    project: Option<String>,
    ms: i64,
    count: i64,
    first: Timestamp,
    last_end: Timestamp,
    latest_id: i64,
    latest_start: Timestamp,
}

/// Measured time of each activity within `[start, end)`, counting overlaps
/// once (activities sorted oldest first).
fn measured(
    activities: &[ActivityRecord],
    start: Timestamp,
    end: Timestamp,
    now: Timestamp,
) -> Vec<i64> {
    let mut cursor = start.0;
    activities
        .iter()
        .map(|a| {
            let s = a.started_at.0.max(cursor).max(start.0);
            let e = a.ended_at.unwrap_or(now).0.min(end.0).min(now.0);
            if e > s {
                cursor = e;
                e - s
            } else {
                0
            }
        })
        .collect()
}

fn group_activities(activities: &[ActivityRecord], ms: &[i64], now: Timestamp) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    for (a, &t) in activities.iter().zip(ms) {
        let key = (a.app_id.clone(), a.title.clone());
        let end = a.ended_at.unwrap_or(now);
        if let Some(&i) = index.get(&key) {
            let g = &mut groups[i];
            g.ms += t;
            g.count += 1;
            g.first = g.first.min(a.started_at);
            g.last_end = g.last_end.max(end);
            if a.started_at >= g.latest_start {
                g.latest_start = a.started_at;
                g.latest_id = a.id;
            }
        } else {
            index.insert(key, groups.len());
            groups.push(Group {
                app_name: a.app_name.clone(),
                title: a.title.clone(),
                project: a.project_name.clone(),
                ms: t,
                count: 1,
                first: a.started_at,
                last_end: end,
                latest_id: a.id,
                latest_start: a.started_at,
            });
        }
    }
    groups
}

fn time_span(first: Timestamp, last: Timestamp, offset: i32) -> String {
    let a = prompt::local_datetime(first.0, offset);
    let b = prompt::local_datetime(last.0, offset);
    // Same local day: "Tue 15 Dec 2026 09:00–10:30".
    match (a.rsplit_once(' '), b.rsplit_once(' ')) {
        (Some((day_a, _)), Some((day_b, time_b))) if day_a == day_b => format!("{a}–{time_b}"),
        _ => format!("{a} – {b}"),
    }
}

/// A window title without the application name many programs append
/// ("Report - Google Chrome" → "Report"), so the model sees it once.
fn strip_app_suffix<'a>(title: &'a str, app: &str) -> &'a str {
    for sep in [" - ", " — ", " – ", " | "] {
        if let Some(rest) = title.strip_suffix(app)
            && let Some(head) = rest.strip_suffix(sep)
        {
            return head.trim();
        }
    }
    if title == app { "" } else { title.trim() }
}

fn group_reference(g: &Group, offset: i32) -> Reference {
    let visits = if g.count > 1 {
        format!(" in {} activities", g.count)
    } else {
        String::new()
    };
    let title = match strip_app_suffix(&g.title, &g.app_name) {
        "" => "(no title)".to_owned(),
        t => t.to_owned(),
    };
    let project = g
        .project
        .as_ref()
        .map(|p| format!(" | project {p}"))
        .unwrap_or_default();
    Reference {
        kind: "activity".into(),
        activity_id: Some(g.latest_id),
        open_at: g.latest_start,
        started_at: g.first,
        ended_at: Some(g.last_end),
        app_name: g.app_name.clone(),
        title: g.title.clone(),
        duration_ms: g.ms,
        count: g.count,
        line: format!(
            "{} | {}{visits} | {} | {title}{project}",
            time_span(g.first, g.last_end, offset),
            prompt::duration(g.ms),
            g.app_name
        ),
    }
}

fn top_list(items: &[(String, i64)], n: usize) -> String {
    items
        .iter()
        .take(n)
        .map(|(name, ms)| format!("{name} {}", prompt::duration(*ms)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Facts computed from activities in a range.
fn range_facts(
    activities: &[ActivityRecord],
    ms: &[i64],
    start: Timestamp,
    end: Timestamp,
    now: Timestamp,
    offset: i32,
    truncated: bool,
) -> Vec<String> {
    let total: i64 = ms.iter().sum();
    let mut facts = vec![format!(
        "Period: {} to {}",
        prompt::local_datetime(start.0, offset),
        prompt::local_datetime(end.min(now).0, offset)
    )];
    let in_progress = activities.iter().any(|a| a.ended_at.is_none());
    facts.push(format!(
        "Measured active time: {}{} (idle time is not counted)",
        prompt::duration(total),
        if in_progress {
            ", including activity still in progress"
        } else {
            ""
        }
    ));
    let mut sessions: Vec<i64> = activities.iter().map(|a| a.session_id).collect();
    sessions.sort_unstable();
    sessions.dedup();
    facts.push(format!(
        "Activities: {} in {} sessions",
        activities.len(),
        sessions.len()
    ));
    let mut apps: HashMap<&str, i64> = HashMap::new();
    let mut projects: HashMap<&str, i64> = HashMap::new();
    for (a, &t) in activities.iter().zip(ms) {
        *apps.entry(a.app_name.as_str()).or_default() += t;
        if let Some(p) = &a.project_name {
            *projects.entry(p.as_str()).or_default() += t;
        }
    }
    let sorted = |m: HashMap<&str, i64>| {
        let mut v: Vec<(String, i64)> = m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v
    };
    let apps = sorted(apps);
    if !apps.is_empty() {
        facts.push(format!("Time by application: {}", top_list(&apps, 6)));
    }
    let projects = sorted(projects);
    if !projects.is_empty() {
        facts.push(format!("Time by project: {}", top_list(&projects, 5)));
    }
    if truncated {
        facts.push(format!(
            "Only the first {MAX_ACTIVITIES} activities of this period were considered"
        ));
    }
    facts
}

impl Runtime {
    /// Activities matching `filter` (oldest first, at most `MAX_ACTIVITIES`).
    fn activities_for(&self, filter: &ActivityFilter) -> CoreResult<(Vec<ActivityRecord>, bool)> {
        let mut out = Vec::new();
        let mut after = None;
        loop {
            let page =
                lock(&self.db).query_activities(filter, SortOrder::OldestFirst, after, 1_000)?;
            out.extend(page.items);
            match page.next_cursor {
                Some(c) if out.len() < MAX_ACTIVITIES as usize => after = Some(c),
                Some(_) => return Ok((out, true)),
                None => return Ok((out, false)),
            }
        }
    }

    /// Page records for a summary (unfiltered or session-filtered scopes).
    fn page_references(
        &self,
        filter: &ActivityFilter,
        start: Timestamp,
        end: Timestamp,
        offset: i32,
    ) -> CoreResult<Vec<Reference>> {
        if filter.app_id.is_some() || filter.project_id.is_some() || filter.text.is_some() {
            return Ok(Vec::new());
        }
        let events = lock(&self.db).browser_events_in_range(start, end, 2_000)?;
        let mut groups: Vec<(String, String, i64, Timestamp, Timestamp, Option<i64>)> = Vec::new();
        for e in events {
            if e.title.is_empty() || filter.session_id.is_some_and(|s| e.session_id != Some(s)) {
                continue;
            }
            match groups
                .iter_mut()
                .find(|g| g.0 == e.domain && g.1 == e.title)
            {
                Some(g) => {
                    g.2 += 1;
                    g.4 = g.4.max(e.occurred_at);
                    if e.activity_id.is_some() {
                        g.5 = e.activity_id;
                    }
                }
                None => groups.push((
                    e.domain,
                    e.title,
                    1,
                    e.occurred_at,
                    e.occurred_at,
                    e.activity_id,
                )),
            }
        }
        groups.sort_by(|a, b| b.2.cmp(&a.2).then(a.3.cmp(&b.3)));
        groups.truncate(MAX_PAGES);
        Ok(groups
            .into_iter()
            .map(|(domain, title, visits, first, last, activity)| Reference {
                kind: "page".into(),
                activity_id: activity,
                open_at: last,
                started_at: first,
                ended_at: Some(last),
                app_name: "Web page".into(),
                title: format!("{title} ({domain})"),
                duration_ms: 0,
                count: visits,
                line: format!(
                    "{} | {visits} visit{} | Web page | {title} ({domain})",
                    time_span(first, last, offset),
                    if visits == 1 { "" } else { "s" }
                ),
            })
            .collect())
    }

    /// Ask the local language model; `Err` carries why it was not used.
    fn ask_model(
        &self,
        messages: &[ChatMessage],
        summary: bool,
    ) -> Result<(String, String), String> {
        let settings = self.ai_settings_snapshot();
        if !settings.enabled {
            return Err("Local AI is turned off. Turn it on in Settings → Local AI.".into());
        }
        let backend = self
            .ai
            .backend(&settings.endpoint)
            .map_err(|e| e.to_string())?;
        let format = if summary {
            prompt::summary_format()
        } else {
            prompt::answer_format()
        };
        let started = Instant::now();
        let result = backend.chat(&settings.language_model, messages, Some(&format));
        let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        match &result {
            Ok(_) => dtm_core::diag::info("ai", "model replied", &[("ms", ms)]),
            Err(e) => dtm_core::diag::failure("ai", "model request failed", e),
        }
        result
            .map(|reply| (reply, settings.language_model))
            .map_err(|e| e.to_string())
    }

    fn finish(reply: &mut GroundedReply, verified: Verified, model: String) {
        reply.not_found = verified.not_found;
        reply.warnings = verified.warnings;
        reply.points = verified
            .points
            .into_iter()
            .map(|p| AiPoint {
                text: p.text,
                sources: p.sources,
                supported: p.supported,
            })
            .collect();
        reply.model = Some(model);
    }

    /// Summary of a period, session, project or application.
    pub fn summarize(&self, request: &SummaryRequest) -> CoreResult<GroundedReply> {
        let started = Instant::now();
        let offset = valid_offset(request.utc_offset_minutes)?;
        let label = validation::bounded_text("label", request.label.trim(), MAX_LABEL_CHARS)?;
        let filter = request.filter.validate()?;
        let (start, end) = required_range(&filter)?;
        let now = Timestamp::now();
        let (activities, truncated) = self.activities_for(&filter)?;
        let ms = measured(&activities, start, end, now);
        let facts = range_facts(&activities, &ms, start, end, now, offset, truncated);
        let mut groups = group_activities(&activities, &ms, now);
        groups.sort_by(|a, b| b.ms.cmp(&a.ms).then(a.first.cmp(&b.first)));
        groups.truncate(MAX_RECORDS);
        groups.sort_by_key(|g| g.first);
        let mut references: Vec<Reference> =
            groups.iter().map(|g| group_reference(g, offset)).collect();
        references.extend(self.page_references(&filter, start, end, offset)?);

        let mut reply = GroundedReply {
            label: label.clone(),
            facts,
            references,
            points: Vec::new(),
            not_found: false,
            warnings: Vec::new(),
            model: None,
            ai_error: None,
            semantic: None,
            took_ms: 0,
        };
        if activities.is_empty() {
            reply.not_found = true;
        } else {
            let lines: Vec<String> = reply.references.iter().map(|r| r.line.clone()).collect();
            let messages = prompt::summary_messages(&label, &reply.facts, &lines);
            match self.ask_model(&messages, true) {
                Ok((raw, model)) => {
                    let verified = prompt::verify_summary(&raw, &lines, &reply.facts);
                    Self::finish(&mut reply, verified, model);
                }
                Err(e) => reply.ai_error = Some(e),
            }
        }
        reply.took_ms = elapsed_ms(started);
        Ok(reply)
    }

    /// Answer a question from recorded activity, citing the records used.
    pub fn ask_memory(&self, request: &MemoryRequest) -> CoreResult<GroundedReply> {
        let started = Instant::now();
        let offset = valid_offset(request.utc_offset_minutes)?;
        let question =
            validation::bounded_text("question", request.question.trim(), MAX_QUESTION_CHARS)?;
        if question.is_empty() {
            return Err(CoreError::invalid("question", "ask something"));
        }
        let label = validation::bounded_text("label", request.label.trim(), MAX_LABEL_CHARS)?;
        if request.history.len() > 20 {
            return Err(CoreError::invalid("history", "too long"));
        }
        let filter = ActivityFilter {
            text: None,
            ..request.filter.validate()?
        };
        let (start, end) = required_range(&filter)?;
        let now = Timestamp::now();

        // Records: what the question is about.
        let (hits, semantic, notice) =
            self.retrieve(&question, &question_keywords(&question), true, &filter, 60)?;
        let mut found: Vec<ActivityRecord> = hits.into_iter().map(|h| h.activity).collect();
        found.sort_by_key(|a| (a.started_at, a.id));
        let found_ms = measured(&found, start, end, now);
        let mut groups = group_activities(&found, &found_ms, now);
        groups.truncate(MAX_RECORDS);
        groups.sort_by_key(|g| g.first);
        let references: Vec<Reference> =
            groups.iter().map(|g| group_reference(g, offset)).collect();

        // Facts: the whole range, for "how long" questions.
        let (all, truncated) = self.activities_for(&filter)?;
        let all_ms = measured(&all, start, end, now);
        let facts = range_facts(&all, &all_ms, start, end, now, offset, truncated);

        let mut reply = GroundedReply {
            label: label.clone(),
            facts,
            references,
            points: Vec::new(),
            not_found: false,
            warnings: notice.into_iter().collect(),
            model: None,
            ai_error: None,
            semantic: Some(semantic),
            took_ms: 0,
        };
        if reply.references.is_empty() {
            reply.not_found = true;
            reply.points = vec![AiPoint {
                text: prompt::NOT_FOUND.into(),
                sources: Vec::new(),
                supported: true,
            }];
        } else {
            let lines: Vec<String> = reply.references.iter().map(|r| r.line.clone()).collect();
            let history: Vec<ChatMessage> = request
                .history
                .iter()
                .rev()
                .take(MAX_HISTORY)
                .rev()
                .flat_map(|t| {
                    [
                        ChatMessage::new("user", prompt::clip(&t.question, MAX_QUESTION_CHARS)),
                        ChatMessage::new("assistant", prompt::clip(&t.answer, 2_000)),
                    ]
                })
                .collect();
            let messages =
                prompt::answer_messages(&question, &label, &reply.facts, &lines, &history);
            match self.ask_model(&messages, false) {
                Ok((raw, model)) => {
                    let notice = std::mem::take(&mut reply.warnings);
                    let verified = prompt::verify_answer(&raw, &lines, &reply.facts);
                    Self::finish(&mut reply, verified, model);
                    reply.warnings.extend(notice);
                }
                Err(e) => reply.ai_error = Some(e),
            }
        }
        reply.took_ms = elapsed_ms(started);
        Ok(reply)
    }

    // ---- settings and status ----------------------------------------------

    pub fn ai_settings(&self) -> AiSettings {
        self.ai_settings_snapshot()
    }

    /// Ollama's state, installed models and index progress. Contacts only
    /// the configured local endpoint.
    pub fn ai_status(&self) -> AiStatus {
        let settings = self.ai_settings_snapshot();
        let installed = find_installation().is_some();
        let (running, version, error, models) = match self.ai.backend(&settings.endpoint) {
            Ok(backend) => match backend.version() {
                Ok(v) => match backend.models() {
                    Ok(m) => (true, Some(v), None, m),
                    Err(e) => (true, Some(v), Some(e.to_string()), Vec::new()),
                },
                Err(e) => (false, None, Some(e.to_string()), Vec::new()),
            },
            Err(e) => (false, None, Some(e.to_string()), Vec::new()),
        };
        let has = |name: &str| models.iter().any(|m| same_model(&m.name, name));
        let mut index = lock(&self.ai.progress).clone();
        if let Ok(counts) = lock(&self.db).semantic_counts(&settings.embedding_model) {
            index.documents = counts.documents;
            index.embedded = counts.embedded;
        }
        AiStatus {
            embedding_ready: has(&settings.embedding_model),
            language_ready: has(&settings.language_model),
            settings,
            installed,
            running,
            version,
            error,
            models,
            index,
        }
    }

    /// Change AI settings. Turning AI on picks installed models when the
    /// configured ones are missing; changing the embedding model removes
    /// vectors of other models.
    pub fn set_ai_settings(&self, new: &AiSettings) -> CoreResult<AiStatus> {
        let mut new = new.validate()?;
        let old = self.ai_settings_snapshot();
        if new.enabled
            && !old.enabled
            && let Ok(models) = self.ai.backend(&new.endpoint).and_then(|b| b.models())
        {
            let has = |name: &str| models.iter().any(|m| same_model(&m.name, name));
            if !has(&new.embedding_model)
                && let Some(m) = models.iter().find(|m| m.embedding)
            {
                new.embedding_model.clone_from(&m.name);
            }
            if !has(&new.language_model)
                && let Some(m) = models.iter().find(|m| !m.embedding)
            {
                new.language_model.clone_from(&m.name);
            }
        }
        {
            let db = lock(&self.db);
            db.set_setting_json(
                SETTINGS_KEY,
                &serde_json::to_value(&new).map_err(|e| CoreError::Internal(e.to_string()))?,
            )?;
            if new.embedding_model != old.embedding_model {
                db.clear_other_embeddings(&new.embedding_model)?;
            }
        }
        *lock(&self.ai.settings) = new.clone();
        self.ai.reset_cache();
        if new.enabled != old.enabled {
            dtm_core::diag::info(
                "ai",
                if new.enabled {
                    "turned on"
                } else {
                    "turned off"
                },
                &[],
            );
        }
        if new != old {
            *lock(&self.ai.progress) = IndexProgress::default();
            self.ai.restart_indexer(&self.db);
        }
        Ok(self.ai_status())
    }

    /// Recompute all embeddings for the current model.
    pub fn rebuild_ai_index(&self) -> CoreResult<AiStatus> {
        let model = self.ai_settings_snapshot().embedding_model;
        lock(&self.db).clear_embeddings(Some(&model))?;
        self.ai.reset_cache();
        self.ai.kick();
        Ok(self.ai_status())
    }

    /// Test hook: use `backend` instead of Ollama.
    #[doc(hidden)]
    pub fn set_ai_backend_for_tests(&self, backend: Arc<dyn ModelBackend>) {
        *lock(&self.ai.factory) = Arc::new(move |_| Ok(Arc::clone(&backend)));
    }

    /// Test hook: run one indexing step now (instead of waiting for the
    /// background thread). Returns texts embedded.
    #[doc(hidden)]
    pub fn index_once_for_tests(&self) -> CoreResult<usize> {
        let settings = self.ai_settings_snapshot();
        let backend = self.ai.backend(&settings.endpoint)?;
        index_step(
            &self.db,
            backend.as_ref(),
            &settings.embedding_model,
            &self.ai.progress,
            &Signal::default(),
        )
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn app_names_are_not_repeated_in_titles() {
        assert_eq!(
            strip_app_suffix("Report - Google Chrome", "Google Chrome"),
            "Report"
        );
        assert_eq!(strip_app_suffix("Google Chrome", "Google Chrome"), "");
        assert_eq!(
            strip_app_suffix("main.rs — Visual Studio Code", "Visual Studio Code"),
            "main.rs"
        );
        assert_eq!(
            strip_app_suffix("Chrome tips", "Google Chrome"),
            "Chrome tips"
        );
        assert_eq!(strip_app_suffix("Notes", "Notepad"), "Notes");
    }

    #[test]
    fn question_keywords_drop_filler_words() {
        assert_eq!(
            question_keywords("What did I work on for the Acme invoice yesterday?"),
            "Acme invoice"
        );
        assert_eq!(question_keywords("when?"), "");
    }

    #[test]
    fn settings_validation() {
        assert!(AiSettings::default().validate().is_ok());
        let remote = AiSettings {
            endpoint: "http://10.0.0.2:11434".into(),
            ..AiSettings::default()
        };
        assert!(remote.validate().is_err());
        let bad_model = AiSettings {
            language_model: "llama3; rm -rf".into(),
            ..AiSettings::default()
        };
        assert!(bad_model.validate().is_err());
        assert!(valid_model("m", "hf.co/org/model:Q4_K_M").is_ok());
    }

    #[test]
    fn overlapping_activities_are_measured_once() {
        let a = |id, s, e: Option<i64>| ActivityRecord {
            id,
            app_id: "x".into(),
            app_name: "X".into(),
            title: String::new(),
            started_at: Timestamp(s),
            ended_at: e.map(Timestamp),
            end_reason: None,
            session_id: 1,
            project_id: None,
            project_name: None,
        };
        let list = [a(1, 0, Some(100)), a(2, 50, Some(150)), a(3, 140, None)];
        let ms = measured(&list, Timestamp(10), Timestamp(1_000), Timestamp(200));
        assert_eq!(ms, vec![90, 50, 50]);
    }
}

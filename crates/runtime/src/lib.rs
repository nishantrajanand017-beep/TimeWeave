//! Application service layer.
//!
//! [`Runtime`] is the composition root of the domain: it opens the database,
//! recovers from crashes, builds the recorder and capture engine, and exposes
//! every operation the UI may perform. **All input validation for IPC
//! commands lives here**, so the Tauri layer stays a thin adapter and the
//! rules are testable without a `WebView`.
//!
//! Folder paths never come from the frontend as free text: the Tauri layer
//! obtains them from a native folder picker and passes them here, where they
//! are validated (exists, is a directory, not a drive root, not a system or
//! user-profile root, not the app's own data folder, no overlap).

mod ai;
mod browser;
mod folders;
mod graph;
mod maintenance;
mod screenshots;
mod settings;
mod signal;
mod timeline;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dtm_capture::{CaptureEngine, CaptureStatus, GitRepo};
use dtm_core::diag;
use dtm_core::error::{CoreError, CoreResult};
use dtm_core::records::{
    ActivityRecord, ApplicationRecord, FileEventRecord, GitEventRecord, PrivacyRuleRecord,
    ProjectRecord, RuleKind,
};
use dtm_core::time::Timestamp;
use dtm_core::validation;
use dtm_platform::PlatformAdapter;
use dtm_processing::Recorder;
use dtm_storage::{DATABASE_FILE_NAME, Database, DeletionReport};
use serde::Serialize;

pub use ai::{
    AiPoint, AiSettings, AiStatus, BackendFactory, GroundedReply, HybridQuery, HybridResult,
    IndexProgress, MemoryRequest, MemoryTurn, Reference, SearchHit, SemanticUse, SummaryRequest,
};
pub use browser::{BrowserSettings, BrowserStatus};
pub use dtm_storage::{IntegrityReport, RetentionPreview};
pub use folders::validate_folder;
pub use graph::{KnowledgeGraphQuery, MAX_NODES_PER_KIND};
pub use maintenance::{
    BackupReport, MAX_KEEP_DAYS, MIN_KEEP_DAYS, RetentionRun, RetentionSettings, RetentionStatus,
};
pub use screenshots::MAX_SCREENSHOT_PAGE;
pub use settings::CaptureSettings;
pub use timeline::{ActivityQuery, MAX_ANALYTICS_DAYS, MAX_PAGE, Order};

/// Longest range a single query may span (92 days).
pub const MAX_RANGE_MS: i64 = 92 * 24 * 60 * 60 * 1000;
/// Largest page of records per query.
pub const MAX_LIMIT: i64 = 5_000;
/// Text the user must type to delete all recorded activity.
pub const DELETE_ALL_CONFIRMATION: &str = "DELETE ALL";
/// Folder (inside the data folder) holding user-taken screenshots.
pub const SCREENSHOTS_DIR: &str = "screenshots";
/// Commits imported when a repository is registered.
const GIT_IMPORT_LIMIT: u32 = 100;

/// Facts about the local database, for the Settings screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DatabaseInfo {
    pub path: String,
    pub schema_version: i64,
    pub fts5: bool,
    /// Set when a corrupt database was moved aside at startup.
    pub recovered_from: Option<String>,
}

pub struct Runtime {
    db: Arc<Mutex<Database>>,
    recorder: Arc<Recorder>,
    engine: CaptureEngine,
    adapter: Arc<dyn PlatformAdapter>,
    browser: Mutex<BrowserSettings>,
    browser_contact: Mutex<Option<Timestamp>>,
    data_dir: PathBuf,
    recovered_from: Option<PathBuf>,
    ai: ai::Ai,
    retention: maintenance::Retention,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime")
            .field("data_dir", &self.data_dir)
            .finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn limit(value: i64) -> CoreResult<u32> {
    let v = validation::in_range("limit", value, 1, MAX_LIMIT)?;
    u32::try_from(v).map_err(|_| CoreError::invalid("limit", "out of range"))
}

fn id(field: &'static str, value: i64) -> CoreResult<i64> {
    validation::in_range(field, value, 1, i64::MAX)
}

impl Runtime {
    /// Open (or create) the database in `data_dir` and build the engine.
    /// Capture starts in the `Stopped` state; it is never started implicitly.
    pub fn new(data_dir: &Path, adapter: Arc<dyn PlatformAdapter>) -> CoreResult<Self> {
        let (db, report) = Database::open(&data_dir.join(DATABASE_FILE_NAME))?;
        let settings = CaptureSettings::load(&db)?;
        let privacy = db.privacy_settings()?;
        let projects = db.list_projects()?;
        let browser = browser::load_settings(&db)?;
        let ai = ai::Ai::load(&db)?;
        let db = Arc::new(Mutex::new(db));
        let recorder = Arc::new(Recorder::new(Arc::clone(&db), settings.session_gap())?);
        let engine = CaptureEngine::new(
            Arc::clone(&adapter),
            Arc::clone(&recorder) as Arc<dyn dtm_capture::EventSink>,
            privacy,
            settings.capture_config(),
        );
        engine.set_repos(repos_of(&projects));
        let runtime = Self {
            db,
            recorder,
            engine,
            adapter,
            browser: Mutex::new(browser),
            browser_contact: Mutex::new(None),
            data_dir: data_dir.to_path_buf(),
            recovered_from: report.recovered_from,
            ai,
            retention: maintenance::Retention::new(),
        };
        diag::info(
            "runtime",
            "database opened",
            &[
                ("schema", lock(&runtime.db).schema_version().unwrap_or(-1)),
                ("created", i64::from(report.created)),
                ("recovered", i64::from(runtime.recovered_from.is_some())),
            ],
        );
        // Indexing runs only if the user turned local AI on.
        runtime.ai.restart_indexer(&runtime.db);
        // Retention runs only if the user turned it on (checked each run).
        runtime.retention.start(&runtime.db, data_dir);
        Ok(runtime)
    }

    // ---- capture lifecycle -------------------------------------------------

    pub fn capture_status(&self) -> CaptureStatus {
        self.engine.status()
    }

    pub fn start_capture(&self) -> CoreResult<CaptureStatus> {
        self.engine.start()?;
        diag::info("capture", "started", &[]);
        Ok(self.engine.status())
    }

    pub fn pause_capture(&self) -> CoreResult<CaptureStatus> {
        self.engine.pause()?;
        diag::info("capture", "paused", &[]);
        Ok(self.engine.status())
    }

    pub fn resume_capture(&self) -> CoreResult<CaptureStatus> {
        self.engine.resume()?;
        diag::info("capture", "resumed", &[]);
        Ok(self.engine.status())
    }

    pub fn stop_capture(&self) -> CoreResult<CaptureStatus> {
        self.engine.stop()?;
        diag::info("capture", "stopped", &[]);
        Ok(self.engine.status())
    }

    /// Stop capture (if active), stop background work and flush. Called
    /// when the app exits.
    pub fn shutdown(&self) {
        self.retention.stop();
        self.ai.stop_indexer();
        self.engine.shutdown();
        lock(&self.db).close_housekeeping();
        diag::info("runtime", "shut down", &[]);
    }

    // ---- activity queries --------------------------------------------------

    pub fn recent_activities(&self, limit_value: i64) -> CoreResult<Vec<ActivityRecord>> {
        let n = limit(limit_value)?;
        lock(&self.db).recent_activities(n)
    }

    pub fn activities_in_range(
        &self,
        start: i64,
        end: i64,
        app_id: Option<&str>,
        project_id: Option<i64>,
        limit_value: i64,
    ) -> CoreResult<Vec<ActivityRecord>> {
        let (start, end) = validation::time_range(start, end, MAX_RANGE_MS)?;
        let app = app_id
            .map(|a| validation::bounded_text("app_id", a, 260))
            .transpose()?
            .filter(|a| !a.is_empty())
            .map(|a| a.to_lowercase());
        let project = project_id.map(|p| id("project_id", p)).transpose()?;
        let n = limit(limit_value)?;
        lock(&self.db).activities_in_range(
            Timestamp(start),
            Timestamp(end),
            app.as_deref(),
            project,
            n,
        )
    }

    pub fn applications(&self) -> CoreResult<Vec<ApplicationRecord>> {
        lock(&self.db).list_applications()
    }

    pub fn file_events(
        &self,
        start: i64,
        end: i64,
        project_id: Option<i64>,
        limit_value: i64,
    ) -> CoreResult<Vec<FileEventRecord>> {
        let (start, end) = validation::time_range(start, end, MAX_RANGE_MS)?;
        let project = project_id.map(|p| id("project_id", p)).transpose()?;
        let n = limit(limit_value)?;
        lock(&self.db).file_events_in_range(Timestamp(start), Timestamp(end), project, n)
    }

    pub fn git_events(
        &self,
        project_id: Option<i64>,
        limit_value: i64,
    ) -> CoreResult<Vec<GitEventRecord>> {
        let project = project_id.map(|p| id("project_id", p)).transpose()?;
        let n = limit(limit_value)?;
        lock(&self.db).git_events(project, n)
    }

    // ---- privacy rules and folders ----------------------------------------

    pub fn rules(&self) -> CoreResult<Vec<PrivacyRuleRecord>> {
        lock(&self.db).list_rules(None)
    }

    fn apply_privacy(&self) -> CoreResult<()> {
        let settings = lock(&self.db).privacy_settings()?;
        self.engine.update_privacy(settings);
        Ok(())
    }

    /// Approve a folder (chosen in the native picker) for file monitoring.
    pub fn approve_folder(&self, path: &Path) -> CoreResult<PrivacyRuleRecord> {
        let folder = validate_folder(path, &self.data_dir)?;
        let db = lock(&self.db);
        for existing in db.list_rules(Some(RuleKind::WatchFolder))? {
            if dtm_privacy::paths::overlaps(&folder, &existing.value) {
                return Err(CoreError::invalid(
                    "path",
                    format!(
                        "overlaps the approved folder {}; remove it first",
                        existing.value
                    ),
                ));
            }
        }
        let rule = db.insert_rule(RuleKind::WatchFolder, &folder, Timestamp::now())?;
        drop(db);
        self.apply_privacy()?;
        Ok(rule)
    }

    /// Exclude a folder inside an approved folder from monitoring.
    pub fn exclude_folder(&self, path: &Path) -> CoreResult<PrivacyRuleRecord> {
        let folder = validate_folder(path, &self.data_dir)?;
        let db = lock(&self.db);
        let inside = db
            .list_rules(Some(RuleKind::WatchFolder))?
            .iter()
            .any(|w| dtm_privacy::paths::is_within(&folder, &w.value));
        if !inside {
            return Err(CoreError::invalid(
                "path",
                "an excluded folder must be inside an approved folder",
            ));
        }
        let rule = db.insert_rule(RuleKind::ExcludeFolder, &folder, Timestamp::now())?;
        drop(db);
        self.apply_privacy()?;
        Ok(rule)
    }

    /// Add an application or window-title exclusion.
    pub fn add_exclusion(&self, kind: &str, value: &str) -> CoreResult<PrivacyRuleRecord> {
        let Some(kind @ (RuleKind::ExcludeApp | RuleKind::ExcludeTitle)) = RuleKind::parse(kind)
        else {
            return Err(CoreError::invalid(
                "kind",
                "must be exclude_app or exclude_title",
            ));
        };
        let value = if kind == RuleKind::ExcludeApp {
            let v = validation::non_empty_text("value", value, 260)?.to_lowercase();
            if v.contains(['/', '\\']) {
                return Err(CoreError::invalid(
                    "value",
                    "enter an executable name such as example.exe, not a path",
                ));
            }
            v
        } else {
            let v = validation::non_empty_text("value", value, 200)?;
            if v.chars().count() < 2 {
                return Err(CoreError::invalid("value", "must be at least 2 characters"));
            }
            v
        };
        let rule = lock(&self.db).insert_rule(kind, &value, Timestamp::now())?;
        self.apply_privacy()?;
        Ok(rule)
    }

    /// Pause or resume monitoring of one approved/excluded folder.
    pub fn set_folder_enabled(&self, rule_id: i64, enabled: bool) -> CoreResult<PrivacyRuleRecord> {
        let rule_id = id("id", rule_id)?;
        let db = lock(&self.db);
        let rule = db
            .get_rule(rule_id)?
            .ok_or_else(|| CoreError::invalid("id", "no such rule"))?;
        if !matches!(rule.kind, RuleKind::WatchFolder | RuleKind::ExcludeFolder) {
            return Err(CoreError::invalid("id", "not a folder rule"));
        }
        db.set_rule_enabled(rule_id, enabled)?;
        let updated = db
            .get_rule(rule_id)?
            .ok_or_else(|| CoreError::Internal("rule vanished".into()))?;
        drop(db);
        self.apply_privacy()?;
        Ok(updated)
    }

    /// Remove any privacy rule (approved folder, exclusion).
    pub fn remove_rule(&self, rule_id: i64) -> CoreResult<()> {
        let rule_id = id("id", rule_id)?;
        if !lock(&self.db).delete_rule(rule_id)? {
            return Err(CoreError::invalid("id", "no such rule"));
        }
        self.apply_privacy()
    }

    // ---- projects ------------------------------------------------------------

    pub fn projects(&self) -> CoreResult<Vec<ProjectRecord>> {
        lock(&self.db).list_projects()
    }

    fn reload_projects(&self) -> CoreResult<()> {
        let projects = lock(&self.db).list_projects()?;
        self.recorder.reload_projects(&projects);
        self.engine.set_repos(repos_of(&projects));
        Ok(())
    }

    /// Register a project rooted at a folder chosen in the native picker.
    pub fn register_project(&self, path: &Path, name: Option<&str>) -> CoreResult<ProjectRecord> {
        let root = validate_folder(path, &self.data_dir)?;
        let default_name = Path::new(&root)
            .file_name()
            .map_or_else(|| root.clone(), |n| n.to_string_lossy().into_owned());
        let name = validation::non_empty_text("name", name.unwrap_or(&default_name), 100)?;
        let git_path = dtm_capture::git::is_repository(Path::new(&root)).then(|| root.clone());
        let project =
            lock(&self.db).insert_project(&name, &root, git_path.as_deref(), Timestamp::now())?;
        self.reload_projects()?;
        if let Some(repo) = git_path {
            self.engine
                .import_git_history(PathBuf::from(repo), GIT_IMPORT_LIMIT);
        }
        Ok(project)
    }

    pub fn remove_project(&self, project_id: i64) -> CoreResult<()> {
        let project_id = id("id", project_id)?;
        if !lock(&self.db).delete_project(project_id)? {
            return Err(CoreError::invalid("id", "no such project"));
        }
        self.reload_projects()
    }

    // ---- deletion ------------------------------------------------------------

    fn ensure_not_recording(&self) -> CoreResult<()> {
        if self.engine.state() == dtm_core::event::CaptureState::Running {
            return Err(CoreError::invalid(
                "state",
                "pause or stop recording before deleting activity",
            ));
        }
        Ok(())
    }

    fn remove_screenshot_files(&self, report: &DeletionReport) {
        maintenance::remove_screenshot_files(&self.data_dir, report);
    }

    /// Permanently delete activity recorded in `[start, end)` (UTC ms).
    pub fn delete_activity_range(&self, start: i64, end: i64) -> CoreResult<DeletionReport> {
        let start = validation::in_range("start", start, 0, i64::MAX / 2)?;
        let end = validation::in_range("end", end, 1, i64::MAX / 2)?;
        if end <= start {
            return Err(CoreError::invalid("end", "must be after start"));
        }
        self.ensure_not_recording()?;
        let report = lock(&self.db).delete_range(Timestamp(start), Timestamp(end))?;
        diag::info(
            "deletion",
            "range deleted",
            &[(
                "activities",
                i64::try_from(report.activities).unwrap_or(i64::MAX),
            )],
        );
        self.ai.reset_cache();
        self.remove_screenshot_files(&report);
        Ok(report)
    }

    /// Permanently delete all recorded activity. `confirmation` must be
    /// exactly [`DELETE_ALL_CONFIRMATION`]. Projects, rules and settings stay.
    pub fn delete_all_activity(&self, confirmation: &str) -> CoreResult<DeletionReport> {
        if confirmation != DELETE_ALL_CONFIRMATION {
            return Err(CoreError::invalid(
                "confirmation",
                format!("type {DELETE_ALL_CONFIRMATION} to confirm"),
            ));
        }
        self.ensure_not_recording()?;
        let report = lock(&self.db).delete_all_activity()?;
        diag::info(
            "deletion",
            "all activity deleted",
            &[(
                "activities",
                i64::try_from(report.activities).unwrap_or(i64::MAX),
            )],
        );
        self.ai.reset_cache();
        self.remove_screenshot_files(&report);
        Ok(report)
    }

    // ---- settings ------------------------------------------------------------

    pub fn capture_settings(&self) -> CoreResult<CaptureSettings> {
        CaptureSettings::load(&lock(&self.db))
    }

    pub fn update_capture_settings(&self, s: CaptureSettings) -> CoreResult<CaptureSettings> {
        s.validate()?;
        s.save(&lock(&self.db))?;
        self.engine.set_config(s.capture_config());
        self.recorder.set_session_gap(s.session_gap());
        Ok(s)
    }

    pub fn database_info(&self) -> CoreResult<DatabaseInfo> {
        let db = lock(&self.db);
        Ok(DatabaseInfo {
            path: db
                .path()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            schema_version: db.schema_version()?,
            fts5: db.fts5_enabled(),
            recovered_from: self
                .recovered_from
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
        })
    }

    /// Wait (bounded) for background Git imports in tests.
    #[doc(hidden)]
    pub fn wait_for_git_events_for_tests(&self, at_least: usize, timeout: Duration) -> usize {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let n = lock(&self.db)
                .git_events(None, 1_000)
                .map_or(0, |v| v.len());
            if n >= at_least || std::time::Instant::now() >= deadline {
                return n;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.engine.shutdown();
    }
}

fn repos_of(projects: &[ProjectRecord]) -> Vec<GitRepo> {
    projects
        .iter()
        .filter_map(|p| p.git_path.as_ref())
        .map(|g| GitRepo {
            path: PathBuf::from(g),
        })
        .collect()
}

#[cfg(test)]
mod tests;

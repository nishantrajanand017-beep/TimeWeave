//! Retention (opt-in automatic deletion of old activity), backup and
//! integrity checks.
//!
//! Retention is **off by default**. When the user turns it on, activity
//! (and its pages, file changes, screenshots and search data) that started
//! more than `keep_days` days ago is deleted — at once, then every
//! [`RETENTION_INTERVAL`] while the app runs. Recent activity, projects,
//! rules and settings are never touched. Each run is logged with counts.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dtm_core::diag;
use dtm_core::error::{CoreError, CoreResult};
use dtm_core::time::Timestamp;
use dtm_core::validation;
use dtm_storage::{Database, DeletionReport, IntegrityReport, RetentionPreview};
use serde::{Deserialize, Serialize};

use crate::signal::Signal;
use crate::{Runtime, SCREENSHOTS_DIR, lock};

const SETTINGS_KEY: &str = "retention.settings";
const LAST_RUN_KEY: &str = "retention.last_run";
pub const MIN_KEEP_DAYS: i64 = 7;
pub const MAX_KEEP_DAYS: i64 = 3650;
const DAY_MS: i64 = 86_400_000;
/// How often retention runs while the app is open.
pub const RETENTION_INTERVAL: Duration = Duration::from_hours(6);
/// Delay before the first run after start-up (keeps start-up fast).
const FIRST_RUN_DELAY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionSettings {
    pub enabled: bool,
    /// Keep activity from the last this many days.
    pub keep_days: i64,
}

impl Default for RetentionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            keep_days: 365,
        }
    }
}

impl RetentionSettings {
    fn validate(self) -> CoreResult<Self> {
        validation::in_range("keep_days", self.keep_days, MIN_KEEP_DAYS, MAX_KEEP_DAYS)?;
        Ok(self)
    }

    fn cutoff(self, now: Timestamp) -> Timestamp {
        Timestamp(now.0 - self.keep_days * DAY_MS)
    }
}

/// The last retention run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionRun {
    pub at: i64,
    pub cutoff: i64,
    pub activities: u64,
    pub browser_events: u64,
    pub file_events: u64,
    pub screenshots: u64,
    /// Error code if the run failed.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RetentionStatus {
    pub settings: RetentionSettings,
    pub last_run: Option<RetentionRun>,
    /// What the current setting would delete now.
    pub preview: RetentionPreview,
}

fn load_settings(db: &Database) -> CoreResult<RetentionSettings> {
    Ok(db
        .setting_json(SETTINGS_KEY)?
        .and_then(|v| serde_json::from_value::<RetentionSettings>(v).ok())
        .and_then(|s| s.validate().ok())
        .unwrap_or_default())
}

fn load_last_run(db: &Database) -> CoreResult<Option<RetentionRun>> {
    Ok(db
        .setting_json(LAST_RUN_KEY)?
        .and_then(|v| serde_json::from_value(v).ok()))
}

/// Remove screenshot files of deleted rows (plain names inside the folder).
pub(crate) fn remove_screenshot_files(data_dir: &Path, report: &DeletionReport) {
    let dir = data_dir.join(SCREENSHOTS_DIR);
    for name in &report.screenshot_files {
        let plain = Path::new(name)
            .file_name()
            .is_some_and(|f| f == name.as_str());
        if plain {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
}

/// One retention run (no-op when off). Records the outcome.
fn run_once(db: &Mutex<Database>, data_dir: &Path, now: Timestamp) -> Option<RetentionRun> {
    let guard = lock(db);
    let settings = load_settings(&guard).ok()?;
    if !settings.enabled {
        return None;
    }
    let cutoff = settings.cutoff(now);
    let mut run = RetentionRun {
        at: now.0,
        cutoff: cutoff.0,
        ..RetentionRun::default()
    };
    match guard.delete_range(Timestamp(0), cutoff) {
        Ok(report) => {
            run.activities = report.activities;
            run.browser_events = report.browser_events;
            run.file_events = report.file_events;
            run.screenshots = report.screenshots;
            drop(guard);
            remove_screenshot_files(data_dir, &report);
            diag::info(
                "retention",
                "old activity deleted",
                &[
                    ("keep_days", settings.keep_days),
                    (
                        "activities",
                        i64::try_from(report.activities).unwrap_or(i64::MAX),
                    ),
                    (
                        "pages",
                        i64::try_from(report.browser_events).unwrap_or(i64::MAX),
                    ),
                    (
                        "screenshots",
                        i64::try_from(report.screenshots).unwrap_or(i64::MAX),
                    ),
                ],
            );
        }
        Err(e) => {
            diag::failure("retention", "run failed", &e);
            run.error = Some(format!("{:?}", e.code()));
            drop(guard);
        }
    }
    if let Ok(v) = serde_json::to_value(&run) {
        let _ = lock(db).set_setting_json(LAST_RUN_KEY, &v);
    }
    Some(run)
}

/// Retention timer thread, while the app runs.
pub(crate) struct Retention {
    timer: Mutex<Option<Arc<Signal>>>,
}

impl Retention {
    pub(crate) fn new() -> Self {
        Self {
            timer: Mutex::new(None),
        }
    }

    pub(crate) fn start(&self, db: &Arc<Mutex<Database>>, data_dir: &Path) {
        self.stop();
        let signal = Arc::new(Signal::default());
        *lock(&self.timer) = Some(Arc::clone(&signal));
        let db = Arc::clone(db);
        let dir: PathBuf = data_dir.to_path_buf();
        let spawned = std::thread::Builder::new()
            .name("dtm-retention".into())
            .spawn(move || {
                if signal.wait(FIRST_RUN_DELAY) {
                    return;
                }
                loop {
                    run_once(&db, &dir, Timestamp::now());
                    if signal.wait(RETENTION_INTERVAL) {
                        return;
                    }
                }
            });
        if spawned.is_err() {
            diag::warn("retention", "could not start timer", &[]);
        }
    }

    pub(crate) fn stop(&self) {
        if let Some(signal) = lock(&self.timer).take() {
            signal.stop();
        }
    }
}

/// Result of a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupReport {
    pub path: String,
    pub bytes: u64,
    pub took_ms: u64,
}

impl Runtime {
    pub fn retention_status(&self) -> CoreResult<RetentionStatus> {
        let db = lock(&self.db);
        let settings = load_settings(&db)?;
        Ok(RetentionStatus {
            settings,
            last_run: load_last_run(&db)?,
            preview: db.retention_preview(settings.cutoff(Timestamp::now()))?,
        })
    }

    /// What keeping only the last `keep_days` days would delete now.
    pub fn preview_retention(&self, keep_days: i64) -> CoreResult<RetentionPreview> {
        let s = RetentionSettings {
            enabled: true,
            keep_days,
        }
        .validate()?;
        lock(&self.db).retention_preview(s.cutoff(Timestamp::now()))
    }

    /// Save retention settings. Turning it on deletes old activity at once.
    pub fn set_retention(&self, settings: RetentionSettings) -> CoreResult<RetentionStatus> {
        let settings = settings.validate()?;
        let value = serde_json::to_value(settings)
            .map_err(|e| CoreError::Internal(format!("settings: {e}")))?;
        lock(&self.db).set_setting_json(SETTINGS_KEY, &value)?;
        diag::info(
            "retention",
            if settings.enabled {
                "turned on"
            } else {
                "turned off"
            },
            &[("keep_days", settings.keep_days)],
        );
        if settings.enabled {
            run_once(&self.db, &self.data_dir, Timestamp::now());
            self.ai.reset_cache();
        }
        self.retention_status()
    }

    /// Write a copy of the database to `dest` (a new file chosen by the
    /// user). Refuses the live database and its companion files.
    pub fn backup_database(&self, dest: &Path) -> CoreResult<BackupReport> {
        let started = std::time::Instant::now();
        let db = lock(&self.db);
        if let Some(live) = db.path() {
            let live = live.to_string_lossy().to_lowercase();
            let target = dest.to_string_lossy().to_lowercase();
            if target.starts_with(&live) {
                return Err(CoreError::invalid(
                    "destination",
                    "choose a different file than the live database",
                ));
            }
        }
        // Write next to the destination, then move into place, so a failed
        // backup never leaves a half-written file under the chosen name.
        let partial = dest.with_extension("partial");
        let _ = std::fs::remove_file(&partial);
        let result = db.backup_to(&partial);
        drop(db);
        let bytes = match result {
            Ok(b) => b,
            Err(e) => {
                let _ = std::fs::remove_file(&partial);
                diag::failure("backup", "backup failed", &e);
                return Err(e);
            }
        };
        if let Err(e) = std::fs::rename(&partial, dest) {
            let _ = std::fs::remove_file(&partial);
            let err = CoreError::Storage(format!("could not save the backup: {e}"));
            diag::failure("backup", "backup failed", &err);
            return Err(err);
        }
        let took_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        diag::info(
            "backup",
            "database backed up",
            &[
                ("bytes", i64::try_from(bytes).unwrap_or(i64::MAX)),
                ("ms", i64::try_from(took_ms).unwrap_or(i64::MAX)),
            ],
        );
        Ok(BackupReport {
            path: dest.to_string_lossy().into_owned(),
            bytes,
            took_ms,
        })
    }

    /// Full integrity check (reads the whole file).
    pub fn check_database(&self) -> CoreResult<IntegrityReport> {
        let report = lock(&self.db).integrity_report()?;
        diag::event(
            if report.ok {
                diag::Level::Info
            } else {
                diag::Level::Error
            },
            "storage",
            if report.ok {
                "integrity check passed"
            } else {
                "integrity check found problems"
            },
            &[
                (
                    "problems",
                    i64::try_from(report.problems.len()).unwrap_or(i64::MAX),
                ),
                (
                    "fk_violations",
                    i64::try_from(report.foreign_key_violations).unwrap_or(i64::MAX),
                ),
                ("ms", i64::try_from(report.took_ms).unwrap_or(i64::MAX)),
            ],
        );
        Ok(report)
    }

    /// Run retention now (tests).
    #[doc(hidden)]
    pub fn run_retention_for_tests(&self, now: Timestamp) -> Option<RetentionRun> {
        run_once(&self.db, &self.data_dir, now)
    }
}

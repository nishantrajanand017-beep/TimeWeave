//! Capture lifecycle and collector threads.
//!
//! State machine (all transitions emit `CaptureStateChanged`):
//!
//! ```text
//!   Stopped --start--> Running --pause--> Paused --resume--> Running
//!      ^                  |                  |
//!      +------stop--------+-------stop-------+
//! ```
//!
//! * `Running`: the window poller observes the foreground window every
//!   `poll_interval`; approved folders are watched; Git repositories of
//!   registered projects are polled every `git_poll_interval`.
//! * `Paused`: collector threads sleep, the folder watcher is dropped and the
//!   privacy gate drops any in-flight event. Nothing is observed.
//! * `Stopped`: collector threads have exited (joined) and the watcher is gone.
//!
//! `stop()` joins the collector threads *before* emitting `Stopped`, so no
//! event can follow it. Capture lives exactly as long as the engine: the
//! application calls [`CaptureEngine::shutdown`] when its window closes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::event::{ActivityEvent, CaptureState, EventPayload};
use dtm_core::time::Timestamp;
use dtm_platform::{PlatformAdapter, ProcessWatch};
use dtm_privacy::{Decision, DropReason, PrivacyGate, PrivacySettings};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;

use crate::EventSink;
use crate::files::{FileDeduper, RenamePairer, is_noise, translate};
use crate::git;
use crate::tracker::{Observation, TrackerConfig, WindowTracker};

/// Tunable capture parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureConfig {
    /// How often the foreground window is sampled.
    pub poll_interval: Duration,
    /// No input for this long marks the user idle (ends the current activity).
    pub idle_threshold: Duration,
    /// A title must be stable this long before it counts as a change.
    pub title_debounce: Duration,
    /// How often registered Git repositories are checked.
    pub git_poll_interval: Duration,
    /// Identical file notifications within this window are merged.
    pub file_dedupe_window: Duration,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(1_000),
            idle_threshold: Duration::from_secs(300),
            title_debounce: Duration::from_secs(2),
            git_poll_interval: Duration::from_secs(60),
            file_dedupe_window: Duration::from_secs(2),
        }
    }
}

/// A repository of a registered project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRepo {
    pub path: PathBuf,
}

/// Snapshot of the engine for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptureStatus {
    pub state: CaptureState,
    /// When the current state began (`None` when stopped since launch).
    pub since: Option<Timestamp>,
    /// Most recent collector error, if any (never contains captured content).
    pub last_error: Option<String>,
    /// Approved folders currently being watched.
    pub watched_folders: usize,
    /// Approved folders that could not be watched (e.g. missing).
    pub folder_errors: Vec<String>,
}

#[derive(Debug)]
struct Control {
    state: CaptureState,
    epoch: u64,
    since: Option<Timestamp>,
}

struct FilePipeline {
    deduper: FileDeduper,
    pairer: RenamePairer,
}

struct Shared {
    control: Mutex<Control>,
    wake: Condvar,
    gate: RwLock<PrivacyGate>,
    config: RwLock<CaptureConfig>,
    repos: RwLock<Vec<GitRepo>>,
    sink: Arc<dyn EventSink>,
    adapter: Arc<dyn PlatformAdapter>,
    last_error: Mutex<Option<String>>,
    last_logged: Mutex<Option<&'static str>>,
    files: Mutex<FilePipeline>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// Show `msg` in the UI; log `kind` (fixed text, no user data) once
    /// per change so a persistent error does not flood the log.
    fn set_error(&self, kind: &'static str, msg: impl Into<String>) {
        let mut last = lock(&self.last_error);
        if last.is_none() || *lock(&self.last_logged) != Some(kind) {
            dtm_core::diag::warn("capture", kind, &[]);
            *lock(&self.last_logged) = Some(kind);
        }
        *last = Some(msg.into());
    }

    fn config(&self) -> CaptureConfig {
        *self.config.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gate → sink. Privacy drops of window focus/title events tell the
    /// sink to end the current activity without revealing anything.
    fn route(&self, at: Timestamp, payload: EventPayload) {
        let event = ActivityEvent::now_with(at, payload);
        let decision = self
            .gate
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .evaluate(&event);
        let result = match decision {
            Decision::Allow => self.sink.accept(event),
            Decision::Drop(DropReason::Paused) => Ok(()),
            Decision::Drop(_) => match event.payload {
                EventPayload::AppFocused { .. } | EventPayload::WindowTitleChanged { .. } => {
                    self.sink.suppressed(at)
                }
                _ => Ok(()),
            },
        };
        if let Err(e) = result {
            self.set_error(
                "could not record activity",
                format!("could not record activity: {e}"),
            );
        }
    }

    /// Block while paused. Returns the current epoch, or `None` when stopped.
    fn wait_running(&self) -> Option<u64> {
        let mut c = lock(&self.control);
        loop {
            match c.state {
                CaptureState::Stopped => return None,
                CaptureState::Paused => {
                    c = self.wake.wait(c).unwrap_or_else(PoisonError::into_inner);
                }
                CaptureState::Running => return Some(c.epoch),
            }
        }
    }

    /// Sleep up to `d`, waking early on any state change. Returns false when stopped.
    fn sleep(&self, d: Duration) -> bool {
        let c = lock(&self.control);
        if c.state == CaptureState::Stopped {
            return false;
        }
        let epoch = c.epoch;
        let state = c.state;
        let (c, _) = self
            .wake
            .wait_timeout_while(c, d, |c| c.state == state && c.epoch == epoch)
            .unwrap_or_else(PoisonError::into_inner);
        c.state != CaptureState::Stopped
    }
}

/// The capture engine. Cheap to share behind an `Arc`.
pub struct CaptureEngine {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    watcher: Mutex<Option<RecommendedWatcher>>,
    watch_report: Mutex<(usize, Vec<String>)>,
}

impl std::fmt::Debug for CaptureEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptureEngine")
            .field("state", &self.state())
            .finish_non_exhaustive()
    }
}

impl CaptureEngine {
    pub fn new(
        adapter: Arc<dyn PlatformAdapter>,
        sink: Arc<dyn EventSink>,
        privacy: PrivacySettings,
        config: CaptureConfig,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                control: Mutex::new(Control {
                    state: CaptureState::Stopped,
                    epoch: 0,
                    since: None,
                }),
                wake: Condvar::new(),
                gate: RwLock::new(PrivacyGate::new(PrivacySettings {
                    paused: false,
                    ..privacy
                })),
                config: RwLock::new(config),
                repos: RwLock::new(Vec::new()),
                sink,
                adapter,
                last_error: Mutex::new(None),
                last_logged: Mutex::new(None),
                files: Mutex::new(FilePipeline {
                    deduper: FileDeduper::new(config.file_dedupe_window),
                    pairer: RenamePairer::default(),
                }),
            }),
            threads: Mutex::new(Vec::new()),
            watcher: Mutex::new(None),
            watch_report: Mutex::new((0, Vec::new())),
        }
    }

    pub fn state(&self) -> CaptureState {
        lock(&self.shared.control).state
    }

    pub fn status(&self) -> CaptureStatus {
        let c = lock(&self.shared.control);
        let (watched, errors) = lock(&self.watch_report).clone();
        CaptureStatus {
            state: c.state,
            since: c.since,
            last_error: lock(&self.shared.last_error).clone(),
            watched_folders: watched,
            folder_errors: errors,
        }
    }

    fn transition(&self, from: &[CaptureState], to: CaptureState) -> CoreResult<()> {
        let mut c = lock(&self.shared.control);
        if !from.contains(&c.state) {
            let msg = match (c.state, to) {
                (CaptureState::Running, CaptureState::Running) => "capture is already running",
                (CaptureState::Paused, CaptureState::Running) => "capture is paused; resume it",
                (CaptureState::Stopped, _) => "capture is not running",
                (CaptureState::Paused, CaptureState::Paused) => "capture is already paused",
                _ => "capture cannot change to that state now",
            };
            return Err(CoreError::invalid("state", msg));
        }
        c.state = to;
        c.since = Some(Timestamp::now());
        if to == CaptureState::Running {
            c.epoch += 1;
        }
        self.shared
            .gate
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .set_paused(to == CaptureState::Paused);
        drop(c);
        self.shared.wake.notify_all();
        Ok(())
    }

    /// Begin capturing. Only valid when stopped.
    pub fn start(&self) -> CoreResult<()> {
        self.transition(&[CaptureState::Stopped], CaptureState::Running)?;
        *lock(&self.shared.last_error) = None;
        *lock(&self.shared.last_logged) = None;
        self.shared.route(
            Timestamp::now(),
            EventPayload::CaptureStateChanged {
                state: CaptureState::Running,
            },
        );
        let mut threads = lock(&self.threads);
        let s = Arc::clone(&self.shared);
        threads.push(spawn("dtm-window", move || window_loop(&s)));
        let s = Arc::clone(&self.shared);
        threads.push(spawn("dtm-git", move || git_loop(&s)));
        drop(threads);
        self.start_watcher();
        Ok(())
    }

    /// Pause capturing. Only valid when running.
    pub fn pause(&self) -> CoreResult<()> {
        self.transition(&[CaptureState::Running], CaptureState::Paused)?;
        self.stop_watcher();
        self.shared.route(
            Timestamp::now(),
            EventPayload::CaptureStateChanged {
                state: CaptureState::Paused,
            },
        );
        Ok(())
    }

    /// How the privacy gate would treat `payload` right now. Used for events
    /// that do not come from the engine's own collectors (browser events,
    /// the window in front when the user takes a screenshot).
    pub fn privacy_decision(&self, payload: EventPayload) -> Decision {
        let event = ActivityEvent::now_with(Timestamp::now(), payload);
        self.shared
            .gate
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .evaluate(&event)
    }

    /// Resume after a pause.
    pub fn resume(&self) -> CoreResult<()> {
        self.transition(&[CaptureState::Paused], CaptureState::Running)?;
        self.shared.route(
            Timestamp::now(),
            EventPayload::CaptureStateChanged {
                state: CaptureState::Running,
            },
        );
        self.start_watcher();
        Ok(())
    }

    /// Stop capturing and join all collector threads.
    pub fn stop(&self) -> CoreResult<()> {
        self.transition(
            &[CaptureState::Running, CaptureState::Paused],
            CaptureState::Stopped,
        )?;
        self.stop_watcher();
        let threads = std::mem::take(&mut *lock(&self.threads));
        for t in threads {
            let _ = t.join();
        }
        self.shared.route(
            Timestamp::now(),
            EventPayload::CaptureStateChanged {
                state: CaptureState::Stopped,
            },
        );
        Ok(())
    }

    /// Stop if running or paused; no-op when already stopped. Used on exit.
    pub fn shutdown(&self) {
        if self.state() != CaptureState::Stopped {
            let _ = self.stop();
        }
    }

    /// Replace the user privacy settings (pause state is preserved) and
    /// re-apply approved folders to the watcher.
    pub fn update_privacy(&self, settings: PrivacySettings) {
        {
            let mut gate = self
                .shared
                .gate
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let paused = gate.settings().paused;
            *gate = PrivacyGate::new(PrivacySettings { paused, ..settings });
        }
        if self.state() == CaptureState::Running {
            self.stop_watcher();
            self.start_watcher();
        } else {
            *lock(&self.watch_report) = (0, Vec::new());
        }
    }

    pub fn set_config(&self, config: CaptureConfig) {
        *self
            .shared
            .config
            .write()
            .unwrap_or_else(PoisonError::into_inner) = config;
        lock(&self.shared.files).deduper = FileDeduper::new(config.file_dedupe_window);
        self.shared.wake.notify_all();
    }

    pub fn config(&self) -> CaptureConfig {
        self.shared.config()
    }

    pub fn set_repos(&self, repos: Vec<GitRepo>) {
        *self
            .shared
            .repos
            .write()
            .unwrap_or_else(PoisonError::into_inner) = repos;
        self.shared.wake.notify_all();
    }

    /// Read recent history of a newly registered repository on a background
    /// thread (bounded to `limit` commits). Runs regardless of capture state,
    /// because registering a project is itself an explicit user action, but
    /// still honours a pause.
    pub fn import_git_history(&self, repo: PathBuf, limit: u32) {
        let s = Arc::clone(&self.shared);
        spawn("dtm-git-import", move || {
            poll_repo(&s, &repo, limit, &mut HashMap::new());
        });
    }

    fn start_watcher(&self) {
        let roots = self
            .shared
            .gate
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .settings()
            .watched_roots
            .clone();
        let mut errors = Vec::new();
        let mut watching = 0;
        if roots.is_empty() {
            *lock(&self.watch_report) = (0, errors);
            return;
        }
        let s = Arc::clone(&self.shared);
        let watcher =
            notify::recommended_watcher(move |res: notify::Result<notify::Event>| match res {
                Ok(event) => on_file_event(&s, &event),
                Err(e) => s.set_error(
                    "folder monitoring error",
                    format!("folder monitoring error: {e}"),
                ),
            });
        let mut watcher = match watcher {
            Ok(w) => w,
            Err(e) => {
                self.shared.set_error(
                    "folder monitoring unavailable",
                    format!("folder monitoring unavailable: {e}"),
                );
                return;
            }
        };
        for root in &roots {
            let path = Path::new(root);
            if !path.is_dir() {
                errors.push(format!("Folder not found: {root}"));
                continue;
            }
            match watcher.watch(path, RecursiveMode::Recursive) {
                Ok(()) => watching += 1,
                Err(e) => errors.push(format!("Cannot monitor {root}: {e}")),
            }
        }
        *lock(&self.watcher) = Some(watcher);
        *lock(&self.watch_report) = (watching, errors);
    }

    fn stop_watcher(&self) {
        // Dropping the watcher unregisters every OS watch.
        let old = lock(&self.watcher).take();
        drop(old);
    }
}

impl Drop for CaptureEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(f)
        .unwrap_or_else(|_| std::thread::spawn(|| {}))
}

fn on_file_event(s: &Shared, event: &notify::Event) {
    let now = Timestamp::now();
    let mut payloads = Vec::new();
    {
        let mut files = lock(&s.files);
        if let Some(stale) = files.pairer.flush_stale(now) {
            payloads.push(stale);
        }
        for p in translate(&event.kind, &event.paths, now, &mut files.pairer) {
            if let EventPayload::FileChanged { path, change, .. } = &p
                && !is_noise(path)
                && files.deduper.admit(now, path, *change)
            {
                payloads.push(p);
            }
        }
    }
    for p in payloads {
        s.route(now, p);
    }
}

/// Exit watches for focused processes: pid → (app id, watch).
type Watches = HashMap<u32, (String, Box<dyn ProcessWatch>)>;
const MAX_WATCHED_PROCESSES: usize = 256;

fn window_loop(s: &Shared) {
    let cfg = s.config();
    let tracker_cfg = |c: &CaptureConfig| TrackerConfig {
        idle_threshold: c.idle_threshold,
        title_debounce: c.title_debounce,
    };
    let mut tracker = WindowTracker::new(tracker_cfg(&cfg), Timestamp::now());
    let mut seen_epoch = 0;
    let mut watches: Watches = HashMap::new();
    while let Some(epoch) = s.wait_running() {
        let cfg = s.config();
        tracker.set_config(tracker_cfg(&cfg));
        let now = Timestamp::now();
        if epoch != seen_epoch {
            tracker.reset(now);
            seen_epoch = epoch;
        }
        let window = match s.adapter.foreground_window() {
            Ok(w) => w,
            Err(e) => {
                s.set_error("window tracking error", format!("window tracking: {e}"));
                None
            }
        };
        let idle_for = s.adapter.idle_duration().unwrap_or(Duration::ZERO);
        let focused_app = window.as_ref().map(|w| w.app_id.clone());
        let (events, new_pid) = tracker.observe(Observation {
            at: now,
            window,
            idle_for,
        });
        if let (Some(pid), Some(app)) = (new_pid, focused_app)
            && watches.len() < MAX_WATCHED_PROCESSES
            && let Some(w) = s.adapter.watch_process(pid)
        {
            watches.insert(pid, (app, w));
        }
        for (at, payload) in events {
            s.route(at, payload);
        }
        let mut closed = Vec::new();
        watches.retain(|_, (app, w)| {
            let exited = w.has_exited();
            if exited {
                closed.push(app.clone());
            }
            !exited
        });
        for app_id in closed {
            s.route(now, EventPayload::AppClosed { app_id });
        }
        if let Err(e) = s.sink.heartbeat(now) {
            s.set_error(
                "could not record heartbeat",
                format!("could not record heartbeat: {e}"),
            );
        }
        if !s.sleep(cfg.poll_interval) {
            break;
        }
    }
}

const GIT_POLL_COMMITS: u32 = 20;

fn git_loop(s: &Shared) {
    let mut heads: HashMap<PathBuf, Option<String>> = HashMap::new();
    while s.wait_running().is_some() {
        let repos = s
            .repos
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for repo in repos {
            poll_repo(s, &repo.path, GIT_POLL_COMMITS, &mut heads);
        }
        if !s.sleep(s.config().git_poll_interval) {
            break;
        }
    }
}

/// Read branch and (if HEAD moved) recent commits of one repository.
fn poll_repo(s: &Shared, repo: &Path, limit: u32, heads: &mut HashMap<PathBuf, Option<String>>) {
    if !repo.is_dir() {
        return;
    }
    let repository = repo.to_string_lossy().into_owned();
    let branch = match git::current_branch(repo) {
        Ok(b) => b,
        Err(e) => {
            s.set_error("git error", format!("Git: {e}"));
            return;
        }
    };
    let now = Timestamp::now();
    if let Some(b) = &branch {
        s.route(
            now,
            EventPayload::GitBranchChanged {
                repository: repository.clone(),
                branch: b.clone(),
            },
        );
    }
    let head = git::head(repo).unwrap_or(None);
    if heads.get(repo) == Some(&head) {
        return;
    }
    heads.insert(repo.to_path_buf(), head);
    match git::recent_commits(repo, limit) {
        Ok(commits) => {
            for c in commits.into_iter().rev() {
                s.route(
                    now,
                    EventPayload::GitCommit {
                        repository: repository.clone(),
                        branch: branch.clone(),
                        commit: c.hash,
                        committed_at: c.committed_at,
                        summary: c.summary,
                    },
                );
            }
        }
        Err(e) => s.set_error("git error", format!("Git: {e}")),
    }
}

#[cfg(test)]
mod tests;

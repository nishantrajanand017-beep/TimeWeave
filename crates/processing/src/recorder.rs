//! The recorder: an [`EventSink`] that persists gated events.
//!
//! Activity model: an *activity* row is one period in which one window of
//! one application had focus. A focus or title change closes the previous
//! activity (end reason `switched`) and opens the next one. Idleness, a
//! privacy suppression, pause and stop also close the open activity
//! (`idle`, `excluded`, `paused`, `stopped`). Rows are immutable once closed
//! (enforced by a database trigger).
//!
//! Lock order is always recorder state → database, so the recorder can be
//! called from several collector threads safely.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dtm_capture::EventSink;
use dtm_core::error::CoreResult;
use dtm_core::event::{ActivityEvent, CaptureState, EventPayload};
use dtm_core::records::ProjectRecord;
use dtm_core::time::Timestamp;
use dtm_storage::{
    ActivityStart, AppEventKind, Database, NewBrowserEvent, NewFileEvent, NewGitEvent,
};

use crate::Pipeline;
use crate::project::ProjectMatcher;
use crate::session::{SessionDecision, Sessionizer};

/// Heartbeats are persisted at most this often.
const HEARTBEAT_EVERY_MS: i64 = 30_000;

#[derive(Debug, Clone)]
struct AppInfo {
    app_id: String,
    app_name: String,
    exe_path: Option<String>,
}

#[derive(Debug)]
struct State {
    sessions: Sessionizer,
    current: Option<i64>,
    last_app: Option<AppInfo>,
    projects: ProjectMatcher,
    last_heartbeat: Timestamp,
}

/// A validated browser event (see `dtm_browser::ValidEvent`).
#[derive(Debug, Clone, Copy)]
pub struct BrowserVisit<'a> {
    pub occurred_at: Timestamp,
    pub kind: &'a str,
    pub url: &'a str,
    pub domain: &'a str,
    pub title: &'a str,
}

/// Shared handle to the database.
pub type SharedDb = Arc<Mutex<Database>>;

pub struct Recorder {
    db: SharedDb,
    pipeline: Pipeline,
    state: Mutex<State>,
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recorder").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Recorder {
    /// Create a recorder. Closes any activity/session left open by a
    /// previous crash (ended at the last heartbeat, reason `interrupted`).
    pub fn new(db: SharedDb, session_gap: Duration) -> CoreResult<Self> {
        let projects = {
            let db = lock(&db);
            db.close_dangling()?;
            db.list_projects()?
        };
        Ok(Self {
            db,
            pipeline: Pipeline::standard(),
            state: Mutex::new(State {
                sessions: Sessionizer::new(session_gap),
                current: None,
                last_app: None,
                projects: ProjectMatcher::new(&projects),
                last_heartbeat: Timestamp(0),
            }),
        })
    }

    pub fn set_session_gap(&self, gap: Duration) {
        lock(&self.state).sessions.set_gap(gap);
    }

    /// Refresh project associations after projects change.
    pub fn reload_projects(&self, projects: &[ProjectRecord]) {
        lock(&self.state).projects = ProjectMatcher::new(projects);
    }

    /// Id of the open activity, if any (diagnostics and tests).
    /// The open session, if capture is recording.
    pub fn current_session(&self) -> Option<i64> {
        lock(&self.state).sessions.current()
    }

    /// Store a browser event that already passed validation and the privacy
    /// gate, linked to the current session and foreground activity. Returns
    /// `None` for a repeat of the previous event.
    pub fn record_browser(&self, event: &BrowserVisit<'_>) -> CoreResult<Option<i64>> {
        let st = lock(&self.state);
        let db = lock(&self.db);
        db.insert_browser_event(&NewBrowserEvent {
            occurred_at: event.occurred_at,
            kind: event.kind,
            url: event.url,
            domain: event.domain,
            title: event.title,
            browser: "chrome",
            session_id: st.sessions.current(),
            activity_id: st.current,
        })
    }

    pub fn current_activity(&self) -> Option<i64> {
        lock(&self.state).current
    }

    fn end_current(st: &mut State, db: &Database, at: Timestamp, reason: &str) -> CoreResult<()> {
        if let Some(id) = st.current.take() {
            db.end_activity(id, at, reason)?;
            st.sessions.touch(at);
        }
        Ok(())
    }

    fn close_session(st: &mut State, db: &Database, at: Timestamp, reason: &str) -> CoreResult<()> {
        if let Some((id, end)) = st.sessions.close(at) {
            db.end_session(id, end, reason)?;
        }
        Ok(())
    }

    fn start_window_activity(
        st: &mut State,
        db: &Database,
        at: Timestamp,
        app: AppInfo,
        title: &str,
    ) -> CoreResult<()> {
        Self::end_current(st, db, at, "switched")?;
        let session_id = match st.sessions.on_activity(at) {
            SessionDecision::Continue(id) => id,
            SessionDecision::StartNew { previous } => {
                if let Some((prev, end)) = previous {
                    db.end_session(prev, end, "inactive")?;
                }
                let id = db.start_session(at)?;
                st.sessions.opened(id, at);
                id
            }
        };
        let project_id = st.projects.match_title(title);
        st.current = db.start_activity(&ActivityStart {
            app_id: &app.app_id,
            app_name: &app.app_name,
            exe_path: app.exe_path.as_deref(),
            title,
            started_at: at,
            session_id,
            project_id,
        })?;
        st.last_app = Some(app);
        Ok(())
    }

    fn app_for(st: &State, db: &Database, app_id: &str) -> CoreResult<AppInfo> {
        if let Some(app) = st.last_app.as_ref().filter(|a| a.app_id == app_id) {
            return Ok(app.clone());
        }
        Ok(AppInfo {
            app_id: app_id.to_owned(),
            app_name: db
                .application_name(app_id)?
                .unwrap_or_else(|| app_id.to_owned()),
            exe_path: None,
        })
    }

    fn handle(&self, event: ActivityEvent) -> CoreResult<()> {
        let at = event.occurred_at;
        let mut st = lock(&self.state);
        let db = lock(&self.db);
        match event.payload {
            EventPayload::AppFocused {
                app_id,
                app_name,
                exe_path,
                title,
            } => {
                let app = AppInfo {
                    app_id,
                    app_name,
                    exe_path,
                };
                Self::start_window_activity(&mut st, &db, at, app, &title)
            }
            EventPayload::WindowTitleChanged { app_id, title } => {
                let app = Self::app_for(&st, &db, &app_id)?;
                Self::start_window_activity(&mut st, &db, at, app, &title)
            }
            EventPayload::AppStarted { app_id, app_name } => {
                db.record_app_event(&app_id, &app_name, AppEventKind::Started, at)
            }
            EventPayload::AppClosed { app_id } => {
                let name = Self::app_for(&st, &db, &app_id)?.app_name;
                db.record_app_event(&app_id, &name, AppEventKind::Closed, at)
            }
            EventPayload::FileChanged {
                path,
                change,
                previous_path,
            } => db
                .insert_file_event(&NewFileEvent {
                    occurred_at: at,
                    project_id: st.projects.match_path(&path),
                    path: &path,
                    previous_path: previous_path.as_deref(),
                    change,
                    session_id: st.sessions.current(),
                })
                .map(|_| ()),
            EventPayload::GitCommit {
                repository,
                branch,
                commit,
                committed_at,
                summary,
            } => match st.projects.match_path(&repository) {
                Some(project_id) => db
                    .insert_git_event(&NewGitEvent::Commit {
                        project_id,
                        branch: branch.as_deref(),
                        hash: &commit,
                        committed_at,
                        summary: &summary,
                        observed_at: at,
                    })
                    .map(|_| ()),
                None => Ok(()),
            },
            EventPayload::GitBranchChanged { repository, branch } => {
                match st.projects.match_path(&repository) {
                    Some(project_id) => db
                        .insert_git_event(&NewGitEvent::BranchChanged {
                            project_id,
                            branch: &branch,
                            observed_at: at,
                        })
                        .map(|_| ()),
                    None => Ok(()),
                }
            }
            EventPayload::IdleStateChanged { idle: true } => {
                Self::end_current(&mut st, &db, at, "idle")
            }
            EventPayload::CaptureStateChanged { state } => match state {
                CaptureState::Paused | CaptureState::Stopped => {
                    let reason = if state == CaptureState::Paused {
                        "paused"
                    } else {
                        "stopped"
                    };
                    Self::end_current(&mut st, &db, at, reason)?;
                    Self::close_session(&mut st, &db, at, reason)
                }
                CaptureState::Running => Ok(()),
            },
            // Screenshots and browser events are stored by the runtime
            // (`Recorder::record_browser`), not through the capture engine.
            EventPayload::IdleStateChanged { idle: false }
            | EventPayload::ScreenshotCaptured { .. }
            | EventPayload::BrowserVisit { .. } => Ok(()),
        }
    }
}

impl EventSink for Recorder {
    fn accept(&self, event: ActivityEvent) -> CoreResult<()> {
        match self.pipeline.run(event)? {
            Some(event) => self.handle(event),
            None => Ok(()),
        }
    }

    fn suppressed(&self, at: Timestamp) -> CoreResult<()> {
        let mut st = lock(&self.state);
        let db = lock(&self.db);
        Self::end_current(&mut st, &db, at, "excluded")
    }

    fn heartbeat(&self, at: Timestamp) -> CoreResult<()> {
        let mut st = lock(&self.state);
        if st.sessions.current().is_none()
            || at.millis_since(st.last_heartbeat) < HEARTBEAT_EVERY_MS
        {
            return Ok(());
        }
        st.last_heartbeat = at;
        lock(&self.db).set_setting_json("capture.heartbeat", &serde_json::json!(at.0))
    }
}

#[cfg(test)]
mod tests;

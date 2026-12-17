//! Applications, sessions, activities and application lifecycle events.

use dtm_core::error::CoreResult;
use dtm_core::records::{ActivityRecord, ApplicationRecord, SessionRecord};
use dtm_core::time::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::{Database, db_err};

/// Data needed to open a new activity row.
#[derive(Debug, Clone)]
pub struct ActivityStart<'a> {
    pub app_id: &'a str,
    pub app_name: &'a str,
    pub exe_path: Option<&'a str>,
    pub title: &'a str,
    pub started_at: Timestamp,
    pub session_id: i64,
    pub project_id: Option<i64>,
}

/// Application lifecycle observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppEventKind {
    Started,
    Closed,
}

pub(crate) const ACTIVITY_SELECT: &str = "SELECT a.id, ap.app_key, ap.display_name, a.title, a.started_at, \
     a.ended_at, a.end_reason, a.session_id, a.project_id, p.name \
     FROM activities a \
     JOIN applications ap ON ap.id = a.application_id \
     LEFT JOIN projects p ON p.id = a.project_id";

pub(crate) fn activity_from_row(r: &Row<'_>) -> rusqlite::Result<ActivityRecord> {
    Ok(ActivityRecord {
        id: r.get(0)?,
        app_id: r.get(1)?,
        app_name: r.get(2)?,
        title: r.get(3)?,
        started_at: Timestamp(r.get(4)?),
        ended_at: r.get::<_, Option<i64>>(5)?.map(Timestamp),
        end_reason: r.get(6)?,
        session_id: r.get(7)?,
        project_id: r.get(8)?,
        project_name: r.get(9)?,
    })
}

impl Database {
    /// Insert or refresh an application; returns its row id.
    pub fn upsert_application(
        &self,
        app_id: &str,
        app_name: &str,
        exe_path: Option<&str>,
        seen_at: Timestamp,
    ) -> CoreResult<i64> {
        self.conn
            .query_row(
                "INSERT INTO applications (app_key, display_name, exe_path, first_seen_at) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(app_key) DO UPDATE SET \
                   display_name = excluded.display_name, \
                   exe_path = COALESCE(excluded.exe_path, applications.exe_path) \
                 RETURNING id",
                params![app_id, app_name, exe_path, seen_at.0],
                |r| r.get(0),
            )
            .map_err(db_err)
    }

    /// Open a new activity. Returns `None` if an identical activity (same
    /// application, start time and title) already exists.
    pub fn start_activity(&self, start: &ActivityStart<'_>) -> CoreResult<Option<i64>> {
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let app_row = self.upsert_application(
            start.app_id,
            start.app_name,
            start.exe_path,
            start.started_at,
        )?;
        let inserted = tx
            .execute(
                "INSERT OR IGNORE INTO activities \
                 (session_id, application_id, project_id, title, started_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    start.session_id,
                    app_row,
                    start.project_id,
                    start.title,
                    start.started_at.0
                ],
            )
            .map_err(db_err)?;
        let id = if inserted == 1 {
            let id = tx.last_insert_rowid();
            if self.fts5_enabled() {
                tx.execute(
                    "INSERT INTO activity_fts (text, kind, ref_id) VALUES (?1, 'activity', ?2)",
                    params![format!("{} {}", start.app_name, start.title), id],
                )
                .map_err(db_err)?;
            }
            Some(id)
        } else {
            None
        };
        tx.commit().map_err(db_err)?;
        Ok(id)
    }

    /// Close an open activity. Closing an already-closed activity is a no-op.
    /// `ended_at` is clamped so it is never before the start.
    pub fn end_activity(&self, id: i64, ended_at: Timestamp, reason: &str) -> CoreResult<bool> {
        let n = self
            .conn
            .execute(
                "UPDATE activities SET ended_at = MAX(started_at, ?2), end_reason = ?3 \
                 WHERE id = ?1 AND ended_at IS NULL",
                params![id, ended_at.0, reason],
            )
            .map_err(db_err)?;
        Ok(n == 1)
    }

    pub fn start_session(&self, at: Timestamp) -> CoreResult<i64> {
        self.conn
            .execute("INSERT INTO sessions (started_at) VALUES (?1)", [at.0])
            .map_err(db_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn end_session(&self, id: i64, at: Timestamp, reason: &str) -> CoreResult<bool> {
        let n = self
            .conn
            .execute(
                "UPDATE sessions SET ended_at = MAX(started_at, ?2), end_reason = ?3 \
                 WHERE id = ?1 AND ended_at IS NULL",
                params![id, at.0, reason],
            )
            .map_err(db_err)?;
        Ok(n == 1)
    }

    /// Close activities and sessions left open by a crash or forced exit.
    /// They end at the last capture heartbeat (or their start, if none),
    /// with reason `interrupted`. Returns (activities, sessions) closed.
    pub fn close_dangling(&self) -> CoreResult<(usize, usize)> {
        let heartbeat: Option<i64> = self
            .setting_json("capture.heartbeat")?
            .and_then(|v| v.as_i64());
        let hb = heartbeat.unwrap_or(0);
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let a = tx
            .execute(
                "UPDATE activities SET ended_at = MAX(started_at, ?1), end_reason = 'interrupted' \
                 WHERE ended_at IS NULL",
                [hb],
            )
            .map_err(db_err)?;
        let s = tx
            .execute(
                "UPDATE sessions SET ended_at = MAX(started_at, ?1), end_reason = 'interrupted' \
                 WHERE ended_at IS NULL",
                [hb],
            )
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok((a, s))
    }

    /// Record an application start/close. Duplicate observations are ignored.
    pub fn record_app_event(
        &self,
        app_id: &str,
        app_name: &str,
        kind: AppEventKind,
        at: Timestamp,
    ) -> CoreResult<()> {
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let app_row = self.upsert_application(app_id, app_name, None, at)?;
        let kind = match kind {
            AppEventKind::Started => "started",
            AppEventKind::Closed => "closed",
        };
        tx.execute(
            "INSERT OR IGNORE INTO app_events (application_id, kind, occurred_at) VALUES (?1, ?2, ?3)",
            params![app_row, kind, at.0],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)
    }

    /// Display name of a known application, if any.
    pub fn application_name(&self, app_id: &str) -> CoreResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT display_name FROM applications WHERE app_key = ?1",
                [app_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)
    }

    pub fn get_activity(&self, id: i64) -> CoreResult<Option<ActivityRecord>> {
        self.conn
            .query_row(
                &format!("{ACTIVITY_SELECT} WHERE a.id = ?1"),
                [id],
                activity_from_row,
            )
            .optional()
            .map_err(db_err)
    }

    /// Activities overlapping `[start, end)`, optionally filtered by
    /// application and project, oldest first.
    pub fn activities_in_range(
        &self,
        start: Timestamp,
        end: Timestamp,
        app_id: Option<&str>,
        project_id: Option<i64>,
        limit: u32,
    ) -> CoreResult<Vec<ActivityRecord>> {
        let sql = format!(
            "{ACTIVITY_SELECT} WHERE a.started_at < ?1 \
             AND (a.ended_at IS NULL OR a.ended_at >= ?2) \
             AND (?3 IS NULL OR ap.app_key = ?3) \
             AND (?4 IS NULL OR a.project_id = ?4) \
             ORDER BY a.started_at, a.id LIMIT ?5"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(
                params![end.0, start.0, app_id, project_id, limit],
                activity_from_row,
            )
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    /// Most recent activities, newest first.
    pub fn recent_activities(&self, limit: u32) -> CoreResult<Vec<ActivityRecord>> {
        let sql = format!("{ACTIVITY_SELECT} ORDER BY a.started_at DESC, a.id DESC LIMIT ?1");
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map([limit], activity_from_row)
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    pub fn list_applications(&self) -> CoreResult<Vec<ApplicationRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, app_key, display_name, exe_path, first_seen_at FROM applications \
                 ORDER BY display_name COLLATE NOCASE",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ApplicationRecord {
                    id: r.get(0)?,
                    app_id: r.get(1)?,
                    display_name: r.get(2)?,
                    exe_path: r.get(3)?,
                    first_seen_at: Timestamp(r.get(4)?),
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    pub fn sessions_in_range(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> CoreResult<Vec<SessionRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, started_at, ended_at, end_reason FROM sessions \
                 WHERE started_at < ?1 AND (ended_at IS NULL OR ended_at >= ?2) ORDER BY started_at",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![end.0, start.0], |r| {
                Ok(SessionRecord {
                    id: r.get(0)?,
                    started_at: Timestamp(r.get(1)?),
                    ended_at: r.get::<_, Option<i64>>(2)?.map(Timestamp),
                    end_reason: r.get(3)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    /// Count of rows in `app_events` (diagnostics and tests).
    pub fn app_event_count(&self) -> CoreResult<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM app_events", [], |r| r.get(0))
            .map_err(db_err)
    }
}

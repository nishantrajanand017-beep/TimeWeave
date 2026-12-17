//! User-requested deletion of recorded activity.
//!
//! Every deletion runs in one transaction: either all affected rows (and
//! their full-text index entries) are removed, or nothing is. Afterwards the
//! WAL is checkpointed and truncated so deleted content does not linger in
//! the write-ahead log; with `secure_delete=ON` freed pages are zeroed.
//!
//! What is deleted:
//!
//! | Data                          | Range deletion                              | Delete all |
//! | ----------------------------- | ------------------------------------------- | ---------- |
//! | activities                    | started in range                            | all        |
//! | sessions                      | started in range and left without activity  | all        |
//! | application start/close       | occurred in range                           | all        |
//! | applications (names/paths)    | kept (still referenced by other activity)   | all        |
//! | file events                   | occurred in range                           | all        |
//! | Git events                    | commit time (or observation) in range       | all        |
//! | browser events, screenshots   | in range                                    | all        |
//! | embeddings of deleted rows    | yes                                         | all        |
//! | semantic texts (+ embeddings) | when no remaining activity/page uses them   | all        |
//! | full-text index entries       | of every deleted row                        | all        |
//!
//! Projects, privacy rules and settings are configuration, not recorded
//! activity, and are never deleted here.

use rusqlite::params;
use serde::Serialize;

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::time::Timestamp;

use crate::{Database, db_err};

/// Counts of deleted rows, plus screenshot files the caller must remove.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DeletionReport {
    pub activities: u64,
    pub sessions: u64,
    pub app_events: u64,
    pub applications: u64,
    pub file_events: u64,
    pub git_events: u64,
    pub browser_events: u64,
    pub screenshots: u64,
    /// File names (relative to the screenshots folder) whose rows were deleted.
    #[serde(skip)]
    pub screenshot_files: Vec<String>,
}

/// SQL selecting the ids of Git events "in range" (commit time if known,
/// otherwise when it was observed).
const GIT_IN_RANGE: &str = "SELECT id FROM git_events WHERE COALESCE(committed_at, observed_at) >= ?1 \
     AND COALESCE(committed_at, observed_at) < ?2";

/// Remove semantic texts no remaining activity or page uses, their
/// embeddings, and the indexing watermark (so re-used row ids are indexed
/// again). Runs inside the deletion transaction.
fn prune_semantic(tx: &rusqlite::Transaction<'_>) -> CoreResult<()> {
    tx.execute_batch(
        "DELETE FROM semantic_docs WHERE kind = 'activity' AND NOT EXISTS \
           (SELECT 1 FROM activities a WHERE a.application_id = semantic_docs.application_id \
            AND a.title = semantic_docs.title); \
         DELETE FROM semantic_docs WHERE kind = 'page' AND NOT EXISTS \
           (SELECT 1 FROM browser_events b WHERE b.domain = semantic_docs.domain \
            AND b.title = semantic_docs.title); \
         DELETE FROM embeddings WHERE owner_kind = 'doc' \
           AND owner_id NOT IN (SELECT id FROM semantic_docs); \
         DELETE FROM settings WHERE key = 'ai.index.watermark';",
    )
    .map_err(db_err)
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

impl Database {
    /// Delete recorded activity in `[start, end)` (UTC ms).
    pub fn delete_range(&self, start: Timestamp, end: Timestamp) -> CoreResult<DeletionReport> {
        if end <= start {
            return Err(CoreError::invalid("end", "must be after start"));
        }
        let (s, e) = (start.0, end.0);
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let mut report = DeletionReport::default();

        let mut stmt = tx
            .prepare(
                "SELECT file_name FROM screenshots WHERE captured_at >= ?1 AND captured_at < ?2",
            )
            .map_err(db_err)?;
        report.screenshot_files = stmt
            .query_map(params![s, e], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        drop(stmt);

        if self.fts5 {
            for (kind, ids) in [
                (
                    "activity",
                    "SELECT id FROM activities WHERE started_at >= ?1 AND started_at < ?2",
                ),
                (
                    "file",
                    "SELECT id FROM file_events WHERE occurred_at >= ?1 AND occurred_at < ?2",
                ),
                ("git", GIT_IN_RANGE),
                (
                    "browser",
                    "SELECT id FROM browser_events WHERE occurred_at >= ?1 AND occurred_at < ?2",
                ),
            ] {
                tx.execute(
                    &format!(
                        "DELETE FROM activity_fts WHERE kind = '{kind}' AND ref_id IN ({ids})"
                    ),
                    params![s, e],
                )
                .map_err(db_err)?;
            }
        }
        tx.execute(
            "DELETE FROM embeddings WHERE owner_kind = 'activity' AND owner_id IN \
             (SELECT id FROM activities WHERE started_at >= ?1 AND started_at < ?2)",
            params![s, e],
        )
        .map_err(db_err)?;

        let run = |sql: &str| -> CoreResult<u64> {
            tx.execute(sql, params![s, e]).map(count).map_err(db_err)
        };
        report.activities =
            run("DELETE FROM activities WHERE started_at >= ?1 AND started_at < ?2")?;
        report.sessions = run(
            "DELETE FROM sessions WHERE started_at >= ?1 AND started_at < ?2 \
             AND NOT EXISTS (SELECT 1 FROM activities a WHERE a.session_id = sessions.id)",
        )?;
        report.app_events =
            run("DELETE FROM app_events WHERE occurred_at >= ?1 AND occurred_at < ?2")?;
        report.file_events =
            run("DELETE FROM file_events WHERE occurred_at >= ?1 AND occurred_at < ?2")?;
        report.git_events = run(&format!(
            "DELETE FROM git_events WHERE id IN ({GIT_IN_RANGE})"
        ))?;
        report.browser_events =
            run("DELETE FROM browser_events WHERE occurred_at >= ?1 AND occurred_at < ?2")?;
        report.screenshots =
            run("DELETE FROM screenshots WHERE captured_at >= ?1 AND captured_at < ?2")?;
        prune_semantic(&tx)?;

        tx.commit().map_err(db_err)?;
        self.purge_wal();
        Ok(report)
    }

    /// Delete **all** recorded activity (configuration is kept).
    pub fn delete_all_activity(&self) -> CoreResult<DeletionReport> {
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let mut report = DeletionReport::default();

        let mut stmt = tx
            .prepare("SELECT file_name FROM screenshots")
            .map_err(db_err)?;
        report.screenshot_files = stmt
            .query_map([], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        drop(stmt);

        let run = |sql: &str| -> CoreResult<u64> { tx.execute(sql, []).map(count).map_err(db_err) };
        if self.fts5 {
            run("DELETE FROM activity_fts")?;
        }
        run("DELETE FROM embeddings")?;
        run("DELETE FROM semantic_docs")?;
        run("DELETE FROM settings WHERE key = 'ai.index.watermark'")?;
        report.screenshots = run("DELETE FROM screenshots")?;
        report.browser_events = run("DELETE FROM browser_events")?;
        report.file_events = run("DELETE FROM file_events")?;
        report.git_events = run("DELETE FROM git_events")?;
        report.app_events = run("DELETE FROM app_events")?;
        report.activities = run("DELETE FROM activities")?;
        report.sessions = run("DELETE FROM sessions")?;
        report.applications = run("DELETE FROM applications")?;
        run("DELETE FROM settings WHERE key = 'capture.heartbeat'")?;

        tx.commit().map_err(db_err)?;
        self.purge_wal();
        Ok(report)
    }

    /// Move committed pages into the main file and truncate the WAL, so
    /// deleted content is not left behind in it. Best effort: a busy
    /// checkpoint is retried at the next write and never loses data.
    fn purge_wal(&self) {
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }
}

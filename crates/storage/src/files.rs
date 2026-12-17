//! File events from approved folders.

use dtm_core::error::CoreResult;
use dtm_core::event::FileChangeKind;
use dtm_core::records::FileEventRecord;
use dtm_core::time::Timestamp;
use rusqlite::params;

use crate::{Database, db_err};

#[derive(Debug, Clone)]
pub struct NewFileEvent<'a> {
    pub occurred_at: Timestamp,
    pub path: &'a str,
    pub previous_path: Option<&'a str>,
    pub change: FileChangeKind,
    pub project_id: Option<i64>,
    pub session_id: Option<i64>,
}

impl Database {
    /// Insert a file event; returns `None` for an exact duplicate.
    pub fn insert_file_event(&self, e: &NewFileEvent<'_>) -> CoreResult<Option<i64>> {
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let n = tx
            .execute(
                "INSERT OR IGNORE INTO file_events \
                 (occurred_at, path, previous_path, change, project_id, session_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    e.occurred_at.0,
                    e.path,
                    e.previous_path,
                    e.change.as_str(),
                    e.project_id,
                    e.session_id
                ],
            )
            .map_err(db_err)?;
        let id = (n == 1).then(|| tx.last_insert_rowid());
        if let (Some(id), true) = (id, self.fts5_enabled()) {
            tx.execute(
                "INSERT INTO activity_fts (text, kind, ref_id) VALUES (?1, 'file', ?2)",
                params![e.path, id],
            )
            .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(id)
    }

    /// File events in `[start, end)`, newest first.
    pub fn file_events_in_range(
        &self,
        start: Timestamp,
        end: Timestamp,
        project_id: Option<i64>,
        limit: u32,
    ) -> CoreResult<Vec<FileEventRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT f.id, f.occurred_at, f.path, f.previous_path, f.change, f.project_id, p.name \
                 FROM file_events f LEFT JOIN projects p ON p.id = f.project_id \
                 WHERE f.occurred_at >= ?1 AND f.occurred_at < ?2 \
                 AND (?3 IS NULL OR f.project_id = ?3) \
                 ORDER BY f.occurred_at DESC, f.id DESC LIMIT ?4",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![start.0, end.0, project_id, limit], |r| {
                Ok(FileEventRecord {
                    id: r.get(0)?,
                    occurred_at: Timestamp(r.get(1)?),
                    path: r.get(2)?,
                    previous_path: r.get(3)?,
                    change: r.get(4)?,
                    project_id: r.get(5)?,
                    project_name: r.get(6)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }
}

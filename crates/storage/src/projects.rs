//! Registered projects.

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::records::ProjectRecord;
use dtm_core::time::Timestamp;
use dtm_privacy::paths;
use rusqlite::{OptionalExtension, Row, params};

use crate::{Database, db_err};

fn project_from_row(r: &Row<'_>) -> rusqlite::Result<ProjectRecord> {
    Ok(ProjectRecord {
        id: r.get(0)?,
        name: r.get(1)?,
        root_path: r.get(2)?,
        git_path: r.get(3)?,
        created_at: Timestamp(r.get(4)?),
    })
}

impl Database {
    /// Register a project. Fails with `InvalidInput` if the root is already registered.
    pub fn insert_project(
        &self,
        name: &str,
        root_path: &str,
        git_path: Option<&str>,
        created_at: Timestamp,
    ) -> CoreResult<ProjectRecord> {
        let root_key = paths::normalize(root_path);
        let n = self
            .conn
            .execute(
                "INSERT OR IGNORE INTO projects (name, root_path, root_key, git_path, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![name, root_path, root_key, git_path, created_at.0],
            )
            .map_err(db_err)?;
        if n == 0 {
            return Err(CoreError::invalid(
                "root",
                "this folder is already a project",
            ));
        }
        let id = self.conn.last_insert_rowid();
        self.get_project(id)?
            .ok_or_else(|| CoreError::Internal("project vanished after insert".into()))
    }

    pub fn get_project(&self, id: i64) -> CoreResult<Option<ProjectRecord>> {
        self.conn
            .query_row(
                "SELECT id, name, root_path, git_path, created_at FROM projects WHERE id = ?1",
                [id],
                project_from_row,
            )
            .optional()
            .map_err(db_err)
    }

    pub fn list_projects(&self) -> CoreResult<Vec<ProjectRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, root_path, git_path, created_at FROM projects \
                 ORDER BY name COLLATE NOCASE",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], project_from_row)
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    /// Delete a project and its Git events. Activities and file events keep
    /// existing but lose the project link. Returns whether it existed.
    pub fn delete_project(&self, id: i64) -> CoreResult<bool> {
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        if self.fts5_enabled() {
            tx.execute(
                "DELETE FROM activity_fts WHERE kind = 'git' AND ref_id IN \
                 (SELECT id FROM git_events WHERE project_id = ?1)",
                [id],
            )
            .map_err(db_err)?;
        }
        let n = tx
            .execute("DELETE FROM projects WHERE id = ?1", [id])
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(n == 1)
    }
}

//! Git metadata events for registered projects.

use dtm_core::error::CoreResult;
use dtm_core::records::GitEventRecord;
use dtm_core::time::Timestamp;
use rusqlite::{OptionalExtension, params};

use crate::{Database, db_err};

#[derive(Debug, Clone)]
pub enum NewGitEvent<'a> {
    Commit {
        project_id: i64,
        branch: Option<&'a str>,
        hash: &'a str,
        committed_at: Timestamp,
        summary: &'a str,
        observed_at: Timestamp,
    },
    BranchChanged {
        project_id: i64,
        branch: &'a str,
        observed_at: Timestamp,
    },
}

impl Database {
    /// Insert a Git event. Commits are unique per project (by hash);
    /// a branch change identical to the last recorded branch is ignored.
    /// Returns the new row id, or `None` for a duplicate.
    pub fn insert_git_event(&self, e: &NewGitEvent<'_>) -> CoreResult<Option<i64>> {
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let id = match e {
            NewGitEvent::Commit {
                project_id,
                branch,
                hash,
                committed_at,
                summary,
                observed_at,
            } => {
                let n = tx
                    .execute(
                        "INSERT OR IGNORE INTO git_events \
                         (project_id, kind, branch, commit_hash, committed_at, summary, observed_at) \
                         VALUES (?1, 'commit', ?2, ?3, ?4, ?5, ?6)",
                        params![project_id, branch, hash, committed_at.0, summary, observed_at.0],
                    )
                    .map_err(db_err)?;
                let id = (n == 1).then(|| tx.last_insert_rowid());
                if let (Some(id), true) = (id, self.fts5_enabled()) {
                    tx.execute(
                        "INSERT INTO activity_fts (text, kind, ref_id) VALUES (?1, 'git', ?2)",
                        params![summary, id],
                    )
                    .map_err(db_err)?;
                }
                id
            }
            NewGitEvent::BranchChanged {
                project_id,
                branch,
                observed_at,
            } => {
                if self.last_branch(*project_id)?.as_deref() == Some(*branch) {
                    None
                } else {
                    tx.execute(
                        "INSERT INTO git_events (project_id, kind, branch, observed_at) \
                         VALUES (?1, 'branch_changed', ?2, ?3)",
                        params![project_id, branch, observed_at.0],
                    )
                    .map_err(db_err)?;
                    Some(tx.last_insert_rowid())
                }
            }
        };
        tx.commit().map_err(db_err)?;
        Ok(id)
    }

    /// The most recently recorded branch for a project.
    pub fn last_branch(&self, project_id: i64) -> CoreResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT branch FROM git_events WHERE project_id = ?1 AND kind = 'branch_changed' \
                 ORDER BY observed_at DESC, id DESC LIMIT 1",
                [project_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)
    }

    /// Whether a commit is already recorded for the project.
    pub fn has_commit(&self, project_id: i64, hash: &str) -> CoreResult<bool> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM git_events WHERE project_id = ?1 AND commit_hash = ?2)",
                params![project_id, hash],
                |r| r.get(0),
            )
            .map_err(db_err)
    }

    /// Git events, newest first (by commit time, falling back to observation time).
    pub fn git_events(
        &self,
        project_id: Option<i64>,
        limit: u32,
    ) -> CoreResult<Vec<GitEventRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT g.id, g.project_id, p.name, g.kind, g.branch, g.commit_hash, g.committed_at, \
                 g.summary, g.observed_at \
                 FROM git_events g JOIN projects p ON p.id = g.project_id \
                 WHERE (?1 IS NULL OR g.project_id = ?1) \
                 ORDER BY COALESCE(g.committed_at, g.observed_at) DESC, g.id DESC LIMIT ?2",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![project_id, limit], |r| {
                Ok(GitEventRecord {
                    id: r.get(0)?,
                    project_id: r.get(1)?,
                    project_name: r.get(2)?,
                    kind: r.get(3)?,
                    branch: r.get(4)?,
                    commit_hash: r.get(5)?,
                    committed_at: r.get::<_, Option<i64>>(6)?.map(Timestamp),
                    summary: r.get(7)?,
                    observed_at: Timestamp(r.get(8)?),
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }
}

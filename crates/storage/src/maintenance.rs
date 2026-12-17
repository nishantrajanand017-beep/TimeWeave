//! Backup, integrity checks, retention counts and housekeeping.

use std::path::Path;

use rusqlite::params;
use serde::Serialize;

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::time::Timestamp;

use crate::{Database, db_err};

/// Result of a full integrity check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IntegrityReport {
    /// `PRAGMA integrity_check` returned `ok` and no foreign key is broken.
    pub ok: bool,
    /// First problems reported by SQLite (table and index names, no data).
    pub problems: Vec<String>,
    pub foreign_key_violations: u64,
    pub took_ms: u64,
}

/// What a retention cutoff would remove (rows recorded before it).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RetentionPreview {
    pub cutoff: i64,
    pub activities: u64,
    pub browser_events: u64,
    pub file_events: u64,
    pub screenshots: u64,
    /// Start of the oldest stored activity, if any.
    pub oldest: Option<i64>,
}

/// Most problems listed in an [`IntegrityReport`].
const MAX_PROBLEMS: usize = 20;

impl Database {
    /// Write a consistent copy of the database to `dest` (`VACUUM INTO`).
    /// `dest` must not exist. Safe while other writes happen: SQLite copies
    /// one snapshot.
    pub fn backup_to(&self, dest: &Path) -> CoreResult<u64> {
        if dest.exists() {
            return Err(CoreError::invalid("destination", "already exists"));
        }
        let dest_str = dest
            .to_str()
            .ok_or_else(|| CoreError::invalid("destination", "not a valid path"))?;
        self.conn
            .execute("VACUUM INTO ?1", params![dest_str])
            .map_err(db_err)?;
        std::fs::metadata(dest)
            .map(|m| m.len())
            .map_err(|e| CoreError::Storage(format!("backup not written: {e}")))
    }

    /// Full `PRAGMA integrity_check` plus `foreign_key_check`.
    pub fn integrity_report(&self) -> CoreResult<IntegrityReport> {
        let started = std::time::Instant::now();
        let mut stmt = self
            .conn
            .prepare("PRAGMA integrity_check")
            .map_err(db_err)?;
        let rows: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        drop(stmt);
        let problems: Vec<String> = rows
            .into_iter()
            .filter(|r| r != "ok")
            .take(MAX_PROBLEMS)
            .collect();
        let mut fk = self
            .conn
            .prepare("PRAGMA foreign_key_check")
            .map_err(db_err)?;
        let violations = fk.query_map([], |_| Ok(())).map_err(db_err)?.count();
        let violations = u64::try_from(violations).unwrap_or(u64::MAX);
        Ok(IntegrityReport {
            ok: problems.is_empty() && violations == 0,
            problems,
            foreign_key_violations: violations,
            took_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }

    /// Rows a retention run with this cutoff would delete.
    pub fn retention_preview(&self, cutoff: Timestamp) -> CoreResult<RetentionPreview> {
        let c = cutoff.0;
        let count = |sql: &str| -> CoreResult<u64> {
            self.conn
                .query_row(sql, params![c], |r| r.get::<_, i64>(0))
                .map(|n| u64::try_from(n).unwrap_or(0))
                .map_err(db_err)
        };
        Ok(RetentionPreview {
            cutoff: c,
            activities: count("SELECT COUNT(*) FROM activities WHERE started_at < ?1")?,
            browser_events: count("SELECT COUNT(*) FROM browser_events WHERE occurred_at < ?1")?,
            file_events: count("SELECT COUNT(*) FROM file_events WHERE occurred_at < ?1")?,
            screenshots: count("SELECT COUNT(*) FROM screenshots WHERE captured_at < ?1")?,
            oldest: self
                .conn
                .query_row("SELECT MIN(started_at) FROM activities", [], |r| r.get(0))
                .map_err(db_err)?,
        })
    }

    /// Housekeeping before the app closes: let SQLite refresh its query
    /// statistics and fold the WAL back into the database file.
    pub fn close_housekeeping(&self) {
        let _ = self.conn.execute_batch("PRAGMA optimize;");
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }
}

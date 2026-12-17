//! Full-text index access (FTS5). Keyword search UI arrives in Phase 2;
//! this exposes the verified index for diagnostics and tests.

use dtm_core::error::{CoreError, CoreResult};
use rusqlite::params;

use crate::{Database, db_err};

impl Database {
    /// Ids of indexed rows of `kind` matching an FTS5 query.
    pub fn fts_match(&self, kind: &str, query: &str, limit: u32) -> CoreResult<Vec<i64>> {
        if !self.fts5_enabled() {
            return Err(CoreError::NotImplemented {
                feature: "full-text search (FTS5 unavailable)",
            });
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT ref_id FROM activity_fts WHERE activity_fts MATCH ?1 AND kind = ?2 \
                 ORDER BY rank LIMIT ?3",
            )
            .map_err(db_err)?;
        let ids = stmt
            .query_map(params![query, kind, limit], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<Vec<i64>, _>>()
            .map_err(db_err)?;
        Ok(ids)
    }
}

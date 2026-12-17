//! Texts and embeddings for local semantic search (schema v4).
//!
//! `semantic_docs` holds one row per distinct searchable text (application +
//! window title, or page title + domain). The indexer in `dtm-runtime` asks
//! for texts without an embedding for the chosen model, computes them with
//! the local model, and stores them back. Vectors are stored as
//! little-endian `f32` bytes; this crate does not interpret them.

use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};

use dtm_core::error::CoreResult;
use dtm_core::records::ActivityRecord;
use dtm_core::time::Timestamp;

use crate::activities::{ACTIVITY_SELECT, activity_from_row};
use crate::{ActivityFilter, Database, db_err};

const WATERMARK_KEY: &str = "ai.index.watermark";

/// How far texts have been collected (highest activity / browser event id).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Watermark {
    activity: i64,
    page: i64,
}

/// A searchable text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticDoc {
    pub id: i64,
    /// `activity` or `page`.
    pub kind: String,
    pub text: String,
}

/// Index size for one embedding model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SemanticCounts {
    pub documents: i64,
    pub embedded: i64,
}

impl Database {
    /// Collect texts of activities and pages recorded since the last call.
    /// Returns how many new texts were added.
    pub fn sync_semantic_docs(&self, now: Timestamp) -> CoreResult<usize> {
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let mark: Watermark = tx
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [WATERMARK_KEY],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(db_err)?
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        let mut added = tx
            .execute(
                "INSERT OR IGNORE INTO semantic_docs \
                   (doc_key, kind, application_id, domain, title, text, created_at) \
                 SELECT 'a:' || a.application_id || ':' || a.title, 'activity', a.application_id, \
                        NULL, a.title, \
                        ap.display_name || CASE WHEN a.title <> '' THEN ': ' || a.title ELSE '' END, \
                        ?2 \
                 FROM activities a JOIN applications ap ON ap.id = a.application_id \
                 WHERE a.id > ?1 GROUP BY a.application_id, a.title",
                params![mark.activity, now.0],
            )
            .map_err(db_err)?;
        added += tx
            .execute(
                "INSERT OR IGNORE INTO semantic_docs \
                   (doc_key, kind, application_id, domain, title, text, created_at) \
                 SELECT 'p:' || b.domain || ':' || b.title, 'page', NULL, b.domain, b.title, \
                        b.title || ' (' || b.domain || ')', ?2 \
                 FROM browser_events b \
                 WHERE b.id > ?1 AND b.title <> '' GROUP BY b.domain, b.title",
                params![mark.page, now.0],
            )
            .map_err(db_err)?;
        let next = Watermark {
            activity: tx
                .query_row("SELECT COALESCE(MAX(id), 0) FROM activities", [], |r| {
                    r.get(0)
                })
                .map_err(db_err)?,
            page: tx
                .query_row("SELECT COALESCE(MAX(id), 0) FROM browser_events", [], |r| {
                    r.get(0)
                })
                .map_err(db_err)?,
        };
        if next != mark {
            tx.execute(
                "INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)",
                params![
                    WATERMARK_KEY,
                    serde_json::to_string(&next).unwrap_or_default()
                ],
            )
            .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(added)
    }

    /// Texts without an embedding for `model`, newest first.
    pub fn pending_semantic_docs(&self, model: &str, limit: u32) -> CoreResult<Vec<SemanticDoc>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT d.id, d.kind, d.text FROM semantic_docs d WHERE NOT EXISTS \
                   (SELECT 1 FROM embeddings e WHERE e.owner_kind = 'doc' \
                    AND e.owner_id = d.id AND e.model = ?1) \
                 ORDER BY d.id DESC LIMIT ?2",
            )
            .map_err(db_err)?;
        stmt.query_map(params![model, limit], |r| {
            Ok(SemanticDoc {
                id: r.get(0)?,
                kind: r.get(1)?,
                text: r.get(2)?,
            })
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
    }

    /// Store embeddings. A vector is stored only if its text still exists
    /// unchanged, so a text deleted while it was being embedded is never
    /// written back. Returns how many were stored.
    pub fn store_embeddings(
        &self,
        model: &str,
        items: &[(SemanticDoc, Vec<u8>, usize)],
    ) -> CoreResult<usize> {
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let mut stored = 0;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO embeddings(owner_kind, owner_id, model, dims, vector) \
                     SELECT 'doc', ?1, ?2, ?3, ?4 \
                     WHERE EXISTS (SELECT 1 FROM semantic_docs WHERE id = ?1 AND text = ?5)",
                )
                .map_err(db_err)?;
            for (doc, vector, dims) in items {
                let dims = i64::try_from(*dims).unwrap_or(0);
                stored += stmt
                    .execute(params![doc.id, model, dims, vector, doc.text])
                    .map_err(db_err)?;
            }
        }
        tx.commit().map_err(db_err)?;
        Ok(stored)
    }

    pub fn semantic_counts(&self, model: &str) -> CoreResult<SemanticCounts> {
        self.conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM semantic_docs), \
                        (SELECT COUNT(*) FROM embeddings WHERE owner_kind = 'doc' AND model = ?1)",
                [model],
                |r| {
                    Ok(SemanticCounts {
                        documents: r.get(0)?,
                        embedded: r.get(1)?,
                    })
                },
            )
            .map_err(db_err)
    }

    /// Cheap change marker for the stored vectors of `model` (count and
    /// highest row id): if it is unchanged, a cached copy is current.
    pub fn embeddings_signature(&self, model: &str) -> CoreResult<(i64, i64)> {
        self.conn
            .query_row(
                "SELECT COUNT(*), COALESCE(MAX(rowid), 0) FROM embeddings \
                 WHERE owner_kind = 'doc' AND model = ?1",
                [model],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(db_err)
    }

    /// All stored vectors of `model`: (text id, raw bytes).
    pub fn load_embeddings(&self, model: &str) -> CoreResult<Vec<(i64, Vec<u8>)>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT owner_id, vector FROM embeddings WHERE owner_kind = 'doc' AND model = ?1",
            )
            .map_err(db_err)?;
        stmt.query_map([model], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)
    }

    /// Remove embeddings: of `model` only, or (with `None`) all of them.
    pub fn clear_embeddings(&self, model: Option<&str>) -> CoreResult<usize> {
        match model {
            Some(m) => self.conn.execute(
                "DELETE FROM embeddings WHERE owner_kind = 'doc' AND model = ?1",
                [m],
            ),
            None => self
                .conn
                .execute("DELETE FROM embeddings WHERE owner_kind = 'doc'", []),
        }
        .map_err(db_err)
    }

    /// Remove embeddings of every model except `model`.
    pub fn clear_other_embeddings(&self, model: &str) -> CoreResult<usize> {
        self.conn
            .execute(
                "DELETE FROM embeddings WHERE owner_kind = 'doc' AND model <> ?1",
                [model],
            )
            .map_err(db_err)
    }

    pub fn semantic_doc(&self, id: i64) -> CoreResult<Option<SemanticDoc>> {
        self.conn
            .query_row(
                "SELECT id, kind, text FROM semantic_docs WHERE id = ?1",
                [id],
                |r| {
                    Ok(SemanticDoc {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        text: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }

    /// Activities a text describes that also match `filter` (its text
    /// condition is ignored), newest first, at most `limit`.
    pub fn semantic_doc_activities(
        &self,
        doc_id: i64,
        filter: &ActivityFilter,
        limit: u32,
    ) -> CoreResult<Vec<ActivityRecord>> {
        let filter = ActivityFilter {
            text: None,
            ..filter.clone()
        };
        let (sql_where, mut values) = self.filter_sql(&filter);
        values.push(Value::Integer(doc_id));
        let d = values.len();
        values.push(Value::Integer(i64::from(limit)));
        let l = values.len();
        let sql = format!(
            "{ACTIVITY_SELECT} JOIN semantic_docs d ON d.id = ?{d} WHERE {sql_where} AND ( \
               (d.kind = 'activity' AND a.application_id = d.application_id AND a.title = d.title) \
               OR (d.kind = 'page' AND a.id IN (SELECT b.activity_id FROM browser_events b \
                   WHERE b.domain = d.domain AND b.title = d.title AND b.activity_id IS NOT NULL))) \
             ORDER BY a.started_at DESC, a.id DESC LIMIT ?{l}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        stmt.query_map(params_from_iter(values), activity_from_row)
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)
    }
}

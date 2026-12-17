//! Timeline read models: filtered and paginated activity queries, time
//! buckets for the week and month views, session summaries and the
//! activity detail view.
//!
//! Every query is bounded (a time range and/or a page size) so the
//! frontend never has to load the whole database.

use std::fmt::Write as _;

use dtm_core::error::CoreResult;
use dtm_core::records::{
    ActivityBucket, ActivityCursor, ActivityDetail, ActivityPage, ActivityRecord, AppShare,
    FileEventRecord, SessionRecord, SessionSummary,
};
use dtm_core::time::Timestamp;
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params, params_from_iter};

use crate::activities::{ACTIVITY_SELECT, activity_from_row};
use crate::{Database, db_err};

/// Most search terms used from one query (the rest are ignored).
const MAX_TERMS: usize = 8;
/// Rows of each kind shown in the detail view.
const DETAIL_ROWS: u32 = 50;

/// Which activities to return. All fields are optional and combined with AND.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityFilter {
    /// Activities overlapping `[start, end)`.
    pub start: Option<Timestamp>,
    pub end: Option<Timestamp>,
    pub app_id: Option<String>,
    pub project_id: Option<i64>,
    pub session_id: Option<i64>,
    /// Words matched against application name and window title.
    pub text: Option<String>,
    /// Match any of the words instead of all of them.
    pub any_word: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    OldestFirst,
    NewestFirst,
}

/// Search terms from free text: letters and digits only, so the user cannot
/// inject FTS5 query syntax.
pub(crate) fn terms(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .take(MAX_TERMS)
        .map(str::to_lowercase)
        .collect()
}

fn like_escape(term: &str) -> String {
    let mut out = String::with_capacity(term.len() + 2);
    out.push('%');
    for c in term.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

impl Database {
    /// `WHERE` clause and parameters for `filter` (activities `a`, applications `ap`).
    pub(crate) fn filter_sql(&self, filter: &ActivityFilter) -> (String, Vec<Value>) {
        let mut clauses = vec!["1 = 1".to_owned()];
        let mut params: Vec<Value> = Vec::new();
        if let Some(end) = filter.end {
            params.push(Value::Integer(end.0));
            clauses.push(format!("a.started_at < ?{}", params.len()));
        }
        if let Some(start) = filter.start {
            params.push(Value::Integer(start.0));
            let n = params.len();
            clauses.push(format!(
                "(a.ended_at IS NULL OR a.ended_at > ?{n} OR a.started_at >= ?{n})"
            ));
        }
        if let Some(app) = &filter.app_id {
            params.push(Value::Text(app.clone()));
            clauses.push(format!("ap.app_key = ?{}", params.len()));
        }
        if let Some(project) = filter.project_id {
            params.push(Value::Integer(project));
            clauses.push(format!("a.project_id = ?{}", params.len()));
        }
        if let Some(session) = filter.session_id {
            params.push(Value::Integer(session));
            clauses.push(format!("a.session_id = ?{}", params.len()));
        }
        let words = filter.text.as_deref().map(terms).unwrap_or_default();
        if !words.is_empty() {
            if self.fts5_enabled() {
                let query = words
                    .iter()
                    .map(|w| format!("\"{w}\"*"))
                    .collect::<Vec<_>>()
                    .join(if filter.any_word { " OR " } else { " " });
                params.push(Value::Text(query));
                clauses.push(format!(
                    "a.id IN (SELECT ref_id FROM activity_fts WHERE activity_fts MATCH ?{} \
                     AND kind = 'activity')",
                    params.len()
                ));
            } else {
                let mut likes = Vec::new();
                for w in words {
                    params.push(Value::Text(like_escape(&w)));
                    likes.push(format!(
                        "(ap.display_name || ' ' || a.title) LIKE ?{} ESCAPE '\\'",
                        params.len()
                    ));
                }
                let joiner = if filter.any_word { " OR " } else { " AND " };
                clauses.push(format!("({})", likes.join(joiner)));
            }
        }
        (clauses.join(" AND "), params)
    }

    /// One page of activities matching `filter`.
    pub fn query_activities(
        &self,
        filter: &ActivityFilter,
        order: SortOrder,
        after: Option<ActivityCursor>,
        limit: u32,
    ) -> CoreResult<ActivityPage> {
        let (mut sql_where, mut values) = self.filter_sql(filter);
        let (cmp, dir) = match order {
            SortOrder::OldestFirst => (">", "ASC"),
            SortOrder::NewestFirst => ("<", "DESC"),
        };
        if let Some(c) = after {
            values.push(Value::Integer(c.started_at.0));
            let t = values.len();
            values.push(Value::Integer(c.id));
            let i = values.len();
            let _ = write!(
                sql_where,
                " AND (a.started_at {cmp} ?{t} OR (a.started_at = ?{t} AND a.id {cmp} ?{i}))"
            );
        }
        values.push(Value::Integer(i64::from(limit) + 1));
        let sql = format!(
            "{ACTIVITY_SELECT} WHERE {sql_where} \
             ORDER BY a.started_at {dir}, a.id {dir} LIMIT ?{}",
            values.len()
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let mut items = stmt
            .query_map(params_from_iter(values), activity_from_row)
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        let more = items.len() > limit as usize;
        items.truncate(limit as usize);
        let next_cursor = more
            .then(|| items.last())
            .flatten()
            .map(|a| ActivityCursor {
                started_at: a.started_at,
                id: a.id,
            });
        Ok(ActivityPage { items, next_cursor })
    }

    /// Foreground time per bucket. `boundaries` are ascending bucket edges
    /// (n + 1 edges for n buckets); open activities count up to `now`.
    /// The range of `filter` is replaced by the boundaries.
    pub fn activity_buckets(
        &self,
        boundaries: &[Timestamp],
        filter: &ActivityFilter,
        now: Timestamp,
    ) -> CoreResult<Vec<ActivityBucket>> {
        let (Some(first), Some(last)) = (boundaries.first(), boundaries.last()) else {
            return Ok(Vec::new());
        };
        let filter = ActivityFilter {
            start: Some(*first),
            end: Some(*last),
            ..filter.clone()
        };
        let (sql_where, values) = self.filter_sql(&filter);
        let sql = format!(
            "SELECT a.started_at, a.ended_at, ap.app_key, ap.display_name \
             FROM activities a JOIN applications ap ON ap.id = a.application_id \
             WHERE {sql_where}"
        );
        let n = boundaries.len().saturating_sub(1);
        let mut active = vec![0_i64; n];
        let mut counts = vec![0_i64; n];
        let mut per_app: Vec<std::collections::HashMap<String, (String, i64)>> =
            vec![std::collections::HashMap::new(); n];

        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let mut rows = stmt.query(params_from_iter(values)).map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let started: i64 = r.get(0).map_err(db_err)?;
            let ended: Option<i64> = r.get(1).map_err(db_err)?;
            let app_key: String = r.get(2).map_err(db_err)?;
            let app_name: String = r.get(3).map_err(db_err)?;
            let end = ended.unwrap_or(now.0).max(started);
            // First bucket whose end is after the activity start.
            let mut i = boundaries[1..].partition_point(|b| b.0 <= started);
            while i < n {
                let (b0, b1) = (boundaries[i].0, boundaries[i + 1].0);
                if b0 >= end && !(started == end && b0 <= started) {
                    break;
                }
                let overlap = end.min(b1) - started.max(b0);
                counts[i] += 1;
                if overlap > 0 {
                    active[i] += overlap;
                    let entry = per_app[i]
                        .entry(app_key.clone())
                        .or_insert_with(|| (app_name.clone(), 0));
                    entry.1 += overlap;
                }
                if end <= b1 {
                    break;
                }
                i += 1;
            }
        }
        Ok((0..n)
            .map(|i| {
                let mut apps: Vec<AppShare> = per_app[i]
                    .drain()
                    .map(|(app_id, (app_name, active_ms))| AppShare {
                        app_id,
                        app_name,
                        active_ms,
                    })
                    .collect();
                apps.sort_by(|a, b| {
                    b.active_ms
                        .cmp(&a.active_ms)
                        .then_with(|| a.app_name.cmp(&b.app_name))
                });
                apps.truncate(3);
                ActivityBucket {
                    start: boundaries[i],
                    end: boundaries[i + 1],
                    active_ms: active[i],
                    activity_count: counts[i],
                    top_apps: apps,
                }
            })
            .collect())
    }

    /// Sessions overlapping `[start, end)` with activity totals.
    pub fn session_summaries(
        &self,
        start: Timestamp,
        end: Timestamp,
        now: Timestamp,
    ) -> CoreResult<Vec<SessionSummary>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT s.id, s.started_at, s.ended_at, s.end_reason, \
                   (SELECT COUNT(*) FROM activities a WHERE a.session_id = s.id), \
                   (SELECT COALESCE(SUM(COALESCE(a.ended_at, ?3) - a.started_at), 0) \
                      FROM activities a WHERE a.session_id = s.id) \
                 FROM sessions s \
                 WHERE s.started_at < ?1 AND (s.ended_at IS NULL OR s.ended_at > ?2 OR s.started_at >= ?2) \
                 ORDER BY s.started_at, s.id",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![end.0, start.0, now.0], |r| {
                Ok(SessionSummary {
                    id: r.get(0)?,
                    started_at: Timestamp(r.get(1)?),
                    ended_at: r.get::<_, Option<i64>>(2)?.map(Timestamp),
                    end_reason: r.get(3)?,
                    activity_count: r.get(4)?,
                    active_ms: r.get::<_, i64>(5)?.max(0),
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    fn session(&self, id: i64) -> CoreResult<Option<SessionRecord>> {
        self.conn
            .query_row(
                "SELECT id, started_at, ended_at, end_reason FROM sessions WHERE id = ?1",
                [id],
                |r| {
                    Ok(SessionRecord {
                        id: r.get(0)?,
                        started_at: Timestamp(r.get(1)?),
                        ended_at: r.get::<_, Option<i64>>(2)?.map(Timestamp),
                        end_reason: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(db_err)
    }

    /// Neighbour of `a` within its session: the previous (`newer = false`)
    /// or next activity in start order.
    fn session_neighbour(&self, a: &ActivityRecord, newer: bool) -> CoreResult<Option<i64>> {
        let (cmp, dir) = if newer { (">", "ASC") } else { ("<", "DESC") };
        self.conn
            .query_row(
                &format!(
                    "SELECT id FROM activities WHERE session_id = ?1 \
                     AND (started_at {cmp} ?2 OR (started_at = ?2 AND id {cmp} ?3)) \
                     ORDER BY started_at {dir}, id {dir} LIMIT 1"
                ),
                params![a.session_id, a.started_at.0, a.id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)
    }

    /// Detail view of one activity, or `None` if it does not exist.
    pub fn activity_detail(&self, id: i64, now: Timestamp) -> CoreResult<Option<ActivityDetail>> {
        let Some(activity) = self.get_activity(id)? else {
            return Ok(None);
        };
        let Some(session) = self.session(activity.session_id)? else {
            return Ok(None);
        };
        let exe_path: Option<String> = self
            .conn
            .query_row(
                "SELECT ap.exe_path FROM activities a JOIN applications ap \
                 ON ap.id = a.application_id WHERE a.id = ?1",
                [id],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        let (session_index, session_count): (i64, i64) = self
            .conn
            .query_row(
                "SELECT \
                   (SELECT COUNT(*) FROM activities WHERE session_id = ?1 \
                      AND (started_at < ?2 OR (started_at = ?2 AND id <= ?3))), \
                   (SELECT COUNT(*) FROM activities WHERE session_id = ?1)",
                params![activity.session_id, activity.started_at.0, id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(db_err)?;
        let previous_id = self.session_neighbour(&activity, false)?;
        let next_id = self.session_neighbour(&activity, true)?;
        let start = activity.started_at;
        let end = Timestamp(activity.ended_at.unwrap_or(now).0.max(start.0 + 1));
        let mut file_events: Vec<FileEventRecord> =
            self.file_events_in_range(start, end, None, DETAIL_ROWS)?;
        file_events.reverse();
        let browser_events = self.browser_events_in_range(start, end, DETAIL_ROWS)?;
        let screenshots = self.screenshots_in_range(start, end, DETAIL_ROWS)?;
        Ok(Some(ActivityDetail {
            activity,
            exe_path,
            session,
            session_index,
            session_count,
            previous_id,
            next_id,
            file_events,
            browser_events,
            screenshots,
        }))
    }
}

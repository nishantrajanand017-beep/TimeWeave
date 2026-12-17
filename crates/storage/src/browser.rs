//! Browser events reported by the companion extension.

use dtm_core::error::CoreResult;
use dtm_core::records::BrowserEventRecord;
use dtm_core::time::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::{Database, db_err};

/// A validated browser event (see `dtm_browser`). The URL has no query
/// string, fragment or credentials.
#[derive(Debug, Clone)]
pub struct NewBrowserEvent<'a> {
    pub occurred_at: Timestamp,
    /// `navigation` or `activation`.
    pub kind: &'a str,
    pub url: &'a str,
    pub domain: &'a str,
    pub title: &'a str,
    pub browser: &'a str,
    pub session_id: Option<i64>,
    pub activity_id: Option<i64>,
}

const SELECT: &str = "SELECT id, occurred_at, kind, url, domain, title, browser, session_id, \
     activity_id FROM browser_events";

fn from_row(r: &Row<'_>) -> rusqlite::Result<BrowserEventRecord> {
    Ok(BrowserEventRecord {
        id: r.get(0)?,
        occurred_at: Timestamp(r.get(1)?),
        kind: r.get(2)?,
        url: r.get(3)?,
        domain: r.get(4)?,
        title: r.get(5)?,
        browser: r.get(6)?,
        session_id: r.get(7)?,
        activity_id: r.get(8)?,
    })
}

impl Database {
    /// Store a browser event. Returns `None` (and stores nothing) when it
    /// repeats the most recent event of the same browser (same URL and
    /// title): browsers report the same page several times while it loads.
    pub fn insert_browser_event(&self, e: &NewBrowserEvent<'_>) -> CoreResult<Option<i64>> {
        let tx = self.conn.unchecked_transaction().map_err(db_err)?;
        let last: Option<(String, String)> = tx
            .query_row(
                "SELECT url, title FROM browser_events WHERE browser = ?1 \
                 ORDER BY occurred_at DESC, id DESC LIMIT 1",
                [e.browser],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db_err)?;
        if last.is_some_and(|(url, title)| url == e.url && title == e.title) {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO browser_events \
             (occurred_at, kind, url, domain, title, browser, session_id, activity_id) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                e.occurred_at.0,
                e.kind,
                e.url,
                e.domain,
                e.title,
                e.browser,
                e.session_id,
                e.activity_id
            ],
        )
        .map_err(db_err)?;
        let id = tx.last_insert_rowid();
        if self.fts5_enabled() {
            tx.execute(
                "INSERT INTO activity_fts (text, kind, ref_id) VALUES (?1, 'browser', ?2)",
                params![format!("{} {}", e.title, e.domain), id],
            )
            .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(Some(id))
    }

    /// Browser events in `[start, end)`, oldest first.
    pub fn browser_events_in_range(
        &self,
        start: Timestamp,
        end: Timestamp,
        limit: u32,
    ) -> CoreResult<Vec<BrowserEventRecord>> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "{SELECT} WHERE occurred_at >= ?1 AND occurred_at < ?2 \
                 ORDER BY occurred_at, id LIMIT ?3"
            ))
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![start.0, end.0, limit], from_row)
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    /// When the most recent browser event was stored.
    pub fn last_browser_event_at(&self) -> CoreResult<Option<Timestamp>> {
        self.conn
            .query_row("SELECT MAX(occurred_at) FROM browser_events", [], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .map(|v| v.map(Timestamp))
            .map_err(db_err)
    }
}

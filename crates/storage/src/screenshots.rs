//! Rows for user-taken screenshots. The images are files managed by the
//! runtime; this module stores only their metadata and file names.

use dtm_core::error::CoreResult;
use dtm_core::records::ScreenshotRecord;
use dtm_core::time::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::{Database, db_err};

#[derive(Debug, Clone)]
pub struct NewScreenshot<'a> {
    pub captured_at: Timestamp,
    /// Plain file name inside the screenshots folder.
    pub file_name: &'a str,
    pub width: u32,
    pub height: u32,
    pub session_id: Option<i64>,
    pub activity_id: Option<i64>,
}

const SELECT: &str = "SELECT s.id, s.captured_at, s.width, s.height, s.session_id, \
     s.activity_id, ap.display_name, a.title, s.file_name \
     FROM screenshots s \
     LEFT JOIN activities a ON a.id = s.activity_id \
     LEFT JOIN applications ap ON ap.id = a.application_id";

fn from_row(r: &Row<'_>) -> rusqlite::Result<(ScreenshotRecord, String)> {
    Ok((
        ScreenshotRecord {
            id: r.get(0)?,
            captured_at: Timestamp(r.get(1)?),
            width: r.get(2)?,
            height: r.get(3)?,
            session_id: r.get(4)?,
            activity_id: r.get(5)?,
            app_name: r.get(6)?,
            title: r.get(7)?,
        },
        r.get(8)?,
    ))
}

impl Database {
    pub fn insert_screenshot(&self, s: &NewScreenshot<'_>) -> CoreResult<i64> {
        self.conn
            .execute(
                "INSERT INTO screenshots \
                 (captured_at, file_name, width, height, session_id, activity_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    s.captured_at.0,
                    s.file_name,
                    s.width,
                    s.height,
                    s.session_id,
                    s.activity_id
                ],
            )
            .map_err(db_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Screenshots, newest first, optionally only before `before` (captured
    /// time, id) for pagination.
    pub fn list_screenshots(
        &self,
        before: Option<(Timestamp, i64)>,
        limit: u32,
    ) -> CoreResult<Vec<ScreenshotRecord>> {
        let (t, i) = before.map_or((i64::MAX, i64::MAX), |(t, i)| (t.0, i));
        let mut stmt = self
            .conn
            .prepare(&format!(
                "{SELECT} WHERE (s.captured_at < ?1 OR (s.captured_at = ?1 AND s.id < ?2)) \
                 ORDER BY s.captured_at DESC, s.id DESC LIMIT ?3"
            ))
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![t, i, limit], from_row)
            .map_err(db_err)?
            .map(|r| r.map(|(rec, _)| rec))
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    /// Screenshots in `[start, end)`, oldest first.
    pub fn screenshots_in_range(
        &self,
        start: Timestamp,
        end: Timestamp,
        limit: u32,
    ) -> CoreResult<Vec<ScreenshotRecord>> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "{SELECT} WHERE s.captured_at >= ?1 AND s.captured_at < ?2 \
                 ORDER BY s.captured_at, s.id LIMIT ?3"
            ))
            .map_err(db_err)?;
        let rows = stmt
            .query_map(params![start.0, end.0, limit], from_row)
            .map_err(db_err)?
            .map(|r| r.map(|(rec, _)| rec))
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    /// A screenshot and its file name.
    pub fn get_screenshot(&self, id: i64) -> CoreResult<Option<(ScreenshotRecord, String)>> {
        self.conn
            .query_row(&format!("{SELECT} WHERE s.id = ?1"), [id], from_row)
            .optional()
            .map_err(db_err)
    }

    /// Delete one screenshot row; returns its file name if it existed.
    pub fn delete_screenshot(&self, id: i64) -> CoreResult<Option<String>> {
        self.conn
            .query_row(
                "DELETE FROM screenshots WHERE id = ?1 RETURNING file_name",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)
    }
}

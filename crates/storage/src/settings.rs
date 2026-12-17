//! Key → JSON settings.

use dtm_core::error::{CoreError, CoreResult};
use rusqlite::OptionalExtension;

use crate::{Database, db_err};

impl Database {
    pub fn setting_json(&self, key: &str) -> CoreResult<Option<serde_json::Value>> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db_err)?;
        raw.map(|s| {
            serde_json::from_str(&s)
                .map_err(|e| CoreError::Storage(format!("invalid setting `{key}`: {e}")))
        })
        .transpose()
    }

    pub fn set_setting_json(&self, key: &str, value: &serde_json::Value) -> CoreResult<()> {
        self.conn
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [key, &value.to_string()],
            )
            .map_err(db_err)?;
        Ok(())
    }
}

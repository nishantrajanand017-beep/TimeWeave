//! User privacy rules (approved folders, exclusions).

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::records::{PrivacyRuleRecord, RuleKind};
use dtm_core::time::Timestamp;
use dtm_privacy::{PrivacySettings, paths};
use rusqlite::{OptionalExtension, Row, params};

use crate::{Database, db_err};

fn rule_from_row(r: &Row<'_>) -> rusqlite::Result<PrivacyRuleRecord> {
    let kind: String = r.get(1)?;
    Ok(PrivacyRuleRecord {
        id: r.get(0)?,
        // The CHECK constraint guarantees a known kind.
        kind: RuleKind::parse(&kind).unwrap_or(RuleKind::ExcludeTitle),
        value: r.get(2)?,
        enabled: r.get::<_, i64>(3)? == 1,
        created_at: Timestamp(r.get(4)?),
    })
}

/// Normalized uniqueness key for a rule value.
fn value_key(kind: RuleKind, value: &str) -> String {
    match kind {
        RuleKind::WatchFolder | RuleKind::ExcludeFolder => paths::normalize(value),
        RuleKind::ExcludeApp | RuleKind::ExcludeTitle => value.trim().to_lowercase(),
    }
}

impl Database {
    pub fn insert_rule(
        &self,
        kind: RuleKind,
        value: &str,
        created_at: Timestamp,
    ) -> CoreResult<PrivacyRuleRecord> {
        let n = self
            .conn
            .execute(
                "INSERT OR IGNORE INTO privacy_rules (kind, value, value_key, enabled, created_at) \
                 VALUES (?1, ?2, ?3, 1, ?4)",
                params![kind.as_str(), value, value_key(kind, value), created_at.0],
            )
            .map_err(db_err)?;
        if n == 0 {
            return Err(CoreError::invalid("value", "this rule already exists"));
        }
        let id = self.conn.last_insert_rowid();
        self.get_rule(id)?
            .ok_or_else(|| CoreError::Internal("rule vanished after insert".into()))
    }

    pub fn get_rule(&self, id: i64) -> CoreResult<Option<PrivacyRuleRecord>> {
        self.conn
            .query_row(
                "SELECT id, kind, value, enabled, created_at FROM privacy_rules WHERE id = ?1",
                [id],
                rule_from_row,
            )
            .optional()
            .map_err(db_err)
    }

    pub fn list_rules(&self, kind: Option<RuleKind>) -> CoreResult<Vec<PrivacyRuleRecord>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, kind, value, enabled, created_at FROM privacy_rules \
                 WHERE (?1 IS NULL OR kind = ?1) ORDER BY kind, value COLLATE NOCASE",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([kind.map(RuleKind::as_str)], rule_from_row)
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        Ok(rows)
    }

    pub fn set_rule_enabled(&self, id: i64, enabled: bool) -> CoreResult<bool> {
        let n = self
            .conn
            .execute(
                "UPDATE privacy_rules SET enabled = ?2 WHERE id = ?1",
                params![id, i64::from(enabled)],
            )
            .map_err(db_err)?;
        Ok(n == 1)
    }

    pub fn delete_rule(&self, id: i64) -> CoreResult<bool> {
        let n = self
            .conn
            .execute("DELETE FROM privacy_rules WHERE id = ?1", [id])
            .map_err(db_err)?;
        Ok(n == 1)
    }

    /// Build gate settings from the enabled rules (pause state not included).
    pub fn privacy_settings(&self) -> CoreResult<PrivacySettings> {
        let mut s = PrivacySettings::default();
        for rule in self.list_rules(None)?.into_iter().filter(|r| r.enabled) {
            match rule.kind {
                RuleKind::WatchFolder => s.watched_roots.push(rule.value),
                RuleKind::ExcludeFolder => s.excluded_folders.push(rule.value),
                RuleKind::ExcludeApp => s.excluded_apps.push(rule.value),
                RuleKind::ExcludeTitle => s.excluded_title_keywords.push(rule.value),
            }
        }
        Ok(s)
    }
}

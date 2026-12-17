//! Schema migrations, tracked with `PRAGMA user_version`.

use dtm_core::error::{CoreError, CoreResult};
use rusqlite::Connection;

use crate::db_err;

enum Step {
    Sql(&'static str),
    /// Create the FTS5 index if (and only if) FTS5 is available.
    Fts5,
}

/// Ordered migrations; index + 1 = schema version.
const STEPS: &[Step] = &[
    Step::Sql(include_str!("../migrations/0001_initial.sql")),
    Step::Fts5,
    Step::Sql(include_str!("../migrations/0003_phase2.sql")),
    Step::Sql(include_str!("../migrations/0004_ai.sql")),
];

/// Schema version after all migrations.
pub const LATEST_VERSION: i64 = 4;

const FTS_SQL: &str = "CREATE VIRTUAL TABLE activity_fts USING fts5(\
     text, kind UNINDEXED, ref_id UNINDEXED, tokenize = 'unicode61 remove_diacritics 2')";

/// Whether the linked SQLite library was compiled with FTS5.
pub fn fts5_compiled_in(conn: &Connection) -> CoreResult<bool> {
    let mut stmt = conn.prepare("PRAGMA compile_options").map_err(db_err)?;
    let options = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(db_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db_err)?;
    Ok(options.iter().any(|o| o == "ENABLE_FTS5"))
}

/// Bring the schema up to [`LATEST_VERSION`]. Returns whether the FTS5
/// index exists afterwards.
pub(crate) fn migrate(conn: &mut Connection) -> CoreResult<bool> {
    debug_assert_eq!(usize::try_from(LATEST_VERSION).ok(), Some(STEPS.len()));
    let current: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(db_err)?;
    if current > LATEST_VERSION {
        return Err(CoreError::Storage(format!(
            "database schema v{current} is newer than this app supports (v{LATEST_VERSION}); \
             refusing to modify it"
        )));
    }
    for (index, step) in STEPS.iter().enumerate() {
        let version = i64::try_from(index).unwrap_or(i64::MAX) + 1;
        if version <= current {
            continue;
        }
        dtm_core::diag::info("storage", "migrating schema", &[("to", version)]);
        let tx = conn.transaction().map_err(db_err)?;
        match step {
            Step::Sql(sql) => tx.execute_batch(sql).map_err(db_err)?,
            Step::Fts5 => {
                let available = fts5_compiled_in(&tx)?;
                if available {
                    tx.execute_batch(FTS_SQL).map_err(db_err)?;
                }
                tx.execute(
                    "INSERT OR REPLACE INTO settings(key, value) VALUES ('storage.fts5', ?1)",
                    [if available { "true" } else { "false" }],
                )
                .map_err(db_err)?;
            }
        }
        tx.pragma_update(None, "user_version", version)
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
    }
    table_exists(conn, "activity_fts")
}

pub(crate) fn table_exists(conn: &Connection, name: &str) -> CoreResult<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = ?1)",
        [name],
        |r| r.get(0),
    )
    .map_err(db_err)
}

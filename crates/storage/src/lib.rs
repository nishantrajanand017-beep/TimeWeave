//! Local persistence.
//!
//! A single SQLite database (WAL mode, foreign keys on) in the application-data
//! directory. Schema changes are applied by [`migrate`] from numbered SQL files
//! in `migrations/`; the FTS5 index is created only after verifying that the
//! linked SQLite actually provides FTS5.
//!
//! All queries are parameterized. Related writes share one transaction.
//! Repositories are `impl Database` blocks split by table group.

mod activities;
mod analytics;
mod browser;
mod db;
mod deletion;
mod files;
mod git;
mod graph;
mod maintenance;
mod migrate;
mod projects;
mod rules;
mod screenshots;
mod search;
mod semantic;
mod settings;
mod timeline;

pub use activities::{ActivityStart, AppEventKind};
pub use analytics::SESSION_BIN_EDGES_MS;
pub use browser::NewBrowserEvent;
pub use db::{Database, OpenReport};
pub use deletion::DeletionReport;
pub use files::NewFileEvent;
pub use git::NewGitEvent;
pub use graph::GraphFilter;
pub use maintenance::{IntegrityReport, RetentionPreview};
pub use migrate::{LATEST_VERSION, fts5_compiled_in};
pub use screenshots::NewScreenshot;
pub use semantic::{SemanticCounts, SemanticDoc};
pub use timeline::{ActivityFilter, SortOrder};

/// File name of the database inside the app-data directory.
pub const DATABASE_FILE_NAME: &str = "timeline.sqlite3";

use dtm_core::error::CoreError;

/// Map a SQLite error into the shared error type.
#[allow(
    clippy::needless_pass_by_value,
    reason = "used point-free as `map_err(db_err)`"
)]
pub(crate) fn db_err(e: rusqlite::Error) -> CoreError {
    CoreError::Storage(e.to_string())
}

#[doc(hidden)]
/// Test hook: whether FTS5 is compiled into the linked SQLite.
pub fn fts5_compiled_in_for_tests(db: &Database) -> bool {
    fts5_compiled_in(&db.conn).unwrap_or(false)
}

impl Database {
    #[doc(hidden)]
    /// Test hook: run raw SQL (used to prove triggers reject tampering).
    pub fn raw_execute_for_tests(&self, sql: &str) -> dtm_core::error::CoreResult<usize> {
        self.conn.execute(sql, []).map_err(db_err)
    }

    /// Row count of `table` (tests only; `table` is a fixed identifier).
    #[doc(hidden)]
    pub fn count_rows_for_tests(&self, table: &str) -> dtm_core::error::CoreResult<usize> {
        self.conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .map(|n| usize::try_from(n).unwrap_or(0))
            .map_err(db_err)
    }
}

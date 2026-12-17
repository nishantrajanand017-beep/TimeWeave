//! Opening, configuring and recovering the database.

use std::path::{Path, PathBuf};
use std::time::Duration;

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::time::Timestamp;
use rusqlite::{Connection, ErrorCode, OpenFlags};

use crate::db_err;
use crate::migrate::migrate;

/// A connection to the activity database.
#[derive(Debug)]
pub struct Database {
    pub(crate) conn: Connection,
    path: Option<PathBuf>,
    pub(crate) fts5: bool,
}

/// What happened while opening the database.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenReport {
    /// The file did not exist and was created.
    pub created: bool,
    /// The existing file was unreadable/corrupt; it was moved aside to this
    /// path and a fresh database was created.
    pub recovered_from: Option<PathBuf>,
}

impl Database {
    /// Open (creating or migrating as needed) the database at `path`.
    ///
    /// A missing file is created. A corrupt file is never deleted: it is
    /// renamed to `<name>.corrupt-<utc-ms>` and a fresh database is created,
    /// which the caller should surface to the user.
    pub fn open(path: &Path) -> CoreResult<(Self, OpenReport)> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| CoreError::Storage(format!("cannot create data directory: {e}")))?;
        }
        let mut report = OpenReport {
            created: !path.exists(),
            ..OpenReport::default()
        };
        match Self::open_checked(path) {
            Ok(db) => Ok((db, report)),
            Err(OpenFailure::Corrupt(_reason)) => {
                let backup = quarantine(path)?;
                let db = Self::open_checked(path).map_err(OpenFailure::into_error)?;
                report.recovered_from = Some(backup);
                Ok((db, report))
            }
            Err(OpenFailure::Other(e)) => Err(e),
        }
    }

    /// A private in-memory database (tests and tooling).
    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory().map_err(db_err)?;
        Self::configure(conn, None).map_err(OpenFailure::into_error)
    }

    fn open_checked(path: &Path) -> Result<Self, OpenFailure> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(OpenFailure::classify)?;
        Self::configure(conn, Some(path.to_path_buf()))
    }

    fn configure(mut conn: Connection, path: Option<PathBuf>) -> Result<Self, OpenFailure> {
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(OpenFailure::classify)?;
        // quick_check reads every page; failures here mean corruption.
        let check: String = conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(OpenFailure::classify)?;
        if check != "ok" {
            return Err(OpenFailure::Corrupt(check));
        }
        conn.pragma_update(None, "foreign_keys", true)
            .map_err(OpenFailure::classify)?;
        if path.is_some() {
            let _mode: String = conn
                .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
                .map_err(OpenFailure::classify)?;
        }
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(OpenFailure::classify)?;
        conn.pragma_update(None, "secure_delete", true)
            .map_err(OpenFailure::classify)?;
        let fts5 = migrate(&mut conn).map_err(OpenFailure::Other)?;
        Ok(Self { conn, path, fts5 })
    }

    /// Whether the FTS5 index exists (verified at open).
    pub fn fts5_enabled(&self) -> bool {
        self.fts5
    }

    /// The database file, or `None` for in-memory databases.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Current schema version.
    pub fn schema_version(&self) -> CoreResult<i64> {
        self.conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db_err)
    }

    /// Whether foreign-key enforcement is active on this connection.
    pub fn foreign_keys_enabled(&self) -> CoreResult<bool> {
        self.conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .map_err(db_err)
    }

    /// Names of all user tables and virtual tables.
    pub fn table_names(&self) -> CoreResult<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' \
                 AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '%_data' \
                 AND name NOT LIKE '%_idx' AND name NOT LIKE '%_content' \
                 AND name NOT LIKE '%_docsize' AND name NOT LIKE '%_config' ORDER BY name",
            )
            .map_err(db_err)?;
        let names = stmt
            .query_map([], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<Vec<String>, _>>()
            .map_err(db_err)?;
        Ok(names)
    }
}

enum OpenFailure {
    Corrupt(String),
    Other(CoreError),
}

impl OpenFailure {
    fn classify(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => {
                Self::Corrupt(e.to_string())
            }
            _ => Self::Other(db_err(e)),
        }
    }

    fn into_error(self) -> CoreError {
        match self {
            Self::Corrupt(reason) => CoreError::Storage(format!("database is corrupt: {reason}")),
            Self::Other(e) => e,
        }
    }
}

/// Move a corrupt database (and its WAL/SHM side files) out of the way.
fn quarantine(path: &Path) -> CoreResult<PathBuf> {
    let suffix = format!("corrupt-{}", Timestamp::now().as_millis());
    let backup = path.with_extension(format!("sqlite3.{suffix}"));
    std::fs::rename(path, &backup)
        .map_err(|e| CoreError::Storage(format!("cannot move corrupt database aside: {e}")))?;
    for side in ["-wal", "-shm"] {
        let mut side_path = path.as_os_str().to_owned();
        side_path.push(side);
        let side_path = PathBuf::from(side_path);
        if side_path.exists() {
            let mut target = backup.as_os_str().to_owned();
            target.push(side);
            let _ = std::fs::rename(&side_path, PathBuf::from(target));
        }
    }
    Ok(backup)
}

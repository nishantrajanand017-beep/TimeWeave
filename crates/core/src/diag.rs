//! Local diagnostics log (`<data folder>\logs\dtm.log`).
//!
//! **Privacy by construction:** messages and field names are `&'static str`
//! and field values are integers, so window titles, URLs, file paths and
//! other recorded data cannot be written here — only fixed text written by
//! developers, numbers and error *codes*. Errors are logged by their
//! [`ErrorCode`], never their message.
//!
//! The file is rotated at [`MAX_BYTES`] (one previous file, `dtm.1.log`, is
//! kept). Logging never fails the caller: if the file cannot be written the
//! line is dropped. Before [`init`] nothing is written.

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::error::{CoreError, ErrorCode};
use crate::time::Timestamp;

/// Rotate when the log reaches this size.
pub const MAX_BYTES: u64 = 1024 * 1024;
/// Folder (inside the data folder) holding the logs.
pub const LOG_DIR: &str = "logs";
const FILE: &str = "dtm.log";
const PREVIOUS: &str = "dtm.1.log";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

#[derive(Debug)]
struct Sink {
    dir: PathBuf,
    file: Option<File>,
    size: u64,
}

static SINK: OnceLock<Mutex<Option<Sink>>> = OnceLock::new();

fn sink() -> &'static Mutex<Option<Sink>> {
    SINK.get_or_init(|| Mutex::new(None))
}

/// Start writing to `<data_dir>\logs\dtm.log`. Calling it again moves the
/// log to the new folder (tests).
pub fn init(data_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = data_dir.join(LOG_DIR);
    std::fs::create_dir_all(&dir)?;
    let (file, size) = open(&dir)?;
    *sink().lock().unwrap_or_else(PoisonError::into_inner) = Some(Sink {
        dir: dir.clone(),
        file: Some(file),
        size,
    });
    Ok(dir)
}

fn open(dir: &Path) -> std::io::Result<(File, u64)> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(FILE))?;
    let size = file.metadata().map_or(0, |m| m.len());
    Ok((file, size))
}

/// Write one line. `fields` are integers only (counts, durations, versions).
pub fn event(
    level: Level,
    area: &'static str,
    message: &'static str,
    fields: &[(&'static str, i64)],
) {
    let mut line = format!(
        "{} {:<5} {area}: {message}",
        utc_iso(Timestamp::now()),
        level.as_str()
    );
    for (k, v) in fields {
        let _ = write!(line, " {k}={v}");
    }
    line.push('\n');
    write_line(&line);
}

pub fn info(area: &'static str, message: &'static str, fields: &[(&'static str, i64)]) {
    event(Level::Info, area, message, fields);
}

pub fn warn(area: &'static str, message: &'static str, fields: &[(&'static str, i64)]) {
    event(Level::Warn, area, message, fields);
}

/// Log a failure by its error code only (messages may contain user data).
pub fn failure(area: &'static str, message: &'static str, error: &CoreError) {
    let mut line = format!(
        "{} {:<5} {area}: {message} code={}",
        utc_iso(Timestamp::now()),
        Level::Error.as_str(),
        code_str(error.code())
    );
    line.push('\n');
    write_line(&line);
}

fn code_str(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::InvalidInput => "invalid_input",
        ErrorCode::NotImplemented => "not_implemented",
        ErrorCode::UnsupportedPlatform => "unsupported_platform",
        ErrorCode::PrivacyBlocked => "privacy_blocked",
        ErrorCode::Storage => "storage",
        ErrorCode::AiUnavailable => "ai_unavailable",
        ErrorCode::Internal => "internal",
    }
}

fn write_line(line: &str) {
    let mut guard = sink().lock().unwrap_or_else(PoisonError::into_inner);
    let Some(s) = guard.as_mut() else {
        return;
    };
    let len = line.len() as u64;
    if s.size + len > MAX_BYTES {
        s.file = None; // close before renaming (Windows)
        let _ = std::fs::rename(s.dir.join(FILE), s.dir.join(PREVIOUS));
        match open(&s.dir) {
            Ok((f, size)) => {
                s.file = Some(f);
                s.size = size;
            }
            Err(_) => return,
        }
    }
    if let Some(f) = s.file.as_mut()
        && f.write_all(line.as_bytes()).is_ok()
    {
        s.size += len;
    }
}

/// The log folder, once [`init`] has run.
pub fn log_dir() -> Option<PathBuf> {
    sink()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|s| s.dir.clone())
}

/// Log panics (location only: a panic message could quote recorded data).
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let mut line = format!("{} ERROR panic:", utc_iso(Timestamp::now()));
        if let Some(loc) = info.location() {
            // Source locations are compile-time paths of this program.
            let _ = write!(line, " at {}:{}", loc.file(), loc.line());
        }
        line.push('\n');
        write_line(&line);
        previous(info);
    }));
}

/// `2026-12-17T09:15:02.123Z`.
pub fn utc_iso(t: Timestamp) -> String {
    let ms = t.0.rem_euclid(1000);
    let secs = t.0.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        sod / 3600,
        (sod / 60) % 60,
        sod % 60
    )
}

/// Days since 1970-01-01 → (year, month, day) (H. Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc() {
        assert_eq!(utc_iso(Timestamp(0)), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            utc_iso(Timestamp(1_797_500_102_123)),
            "2026-12-17T09:35:02.123Z"
        );
        assert_eq!(
            utc_iso(Timestamp(951_782_400_000)),
            "2000-02-29T00:00:00.000Z"
        );
    }

    #[test]
    fn writes_codes_not_messages_and_rotates() {
        let dir = tempfile::tempdir().unwrap();
        init(dir.path()).unwrap();
        info("test", "started", &[("schema", 4)]);
        failure(
            "test",
            "query failed",
            &CoreError::Storage("C:\\Users\\someone\\secret title".into()),
        );
        let text = std::fs::read_to_string(dir.path().join("logs").join(FILE)).unwrap();
        assert!(text.contains("INFO  test: started schema=4"));
        assert!(text.contains("ERROR test: query failed code=storage"));
        assert!(!text.contains("secret"));

        // Fill past the limit: one previous file is kept.
        for _ in 0..30_000 {
            info("test", "filler line for rotation", &[("n", 1)]);
        }
        let logs = dir.path().join("logs");
        assert!(logs.join(PREVIOUS).exists());
        assert!(std::fs::metadata(logs.join(FILE)).unwrap().len() <= MAX_BYTES);
        assert_eq!(log_dir().as_deref(), Some(logs.as_path()));
    }
}

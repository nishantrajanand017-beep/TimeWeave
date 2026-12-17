//! Monitoring of user-approved folders.
//!
//! Uses the OS change-notification API through `notify`
//! (`ReadDirectoryChangesW` on Windows). Only *paths and change kinds* are
//! observed; files are never opened or read.
//!
//! [`FileDeduper`] suppresses the bursts of identical notifications editors
//! and the OS produce for a single save. [`translate`] maps raw notifications
//! to contract payloads, pairing Windows' separate rename-from / rename-to
//! notifications into one `Renamed` event.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dtm_core::event::{EventPayload, FileChangeKind};
use dtm_core::time::Timestamp;
use notify::event::{EventKind, ModifyKind, RenameMode};

/// An unmatched rename "from" older than this is treated as a move-out.
const PAIR_WINDOW_MS: i64 = 1_000;

/// Editor/browser temporary-file suffixes (compared against a lowercase name).
const TEMP_SUFFIXES: [&str; 5] = [".tmp", "~", ".swp", ".crdownload", ".part"];

/// Strip the Windows verbatim prefix and return a display path.
pub fn display_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned()
}

/// Paths that are pure noise for an activity history: Git internals (Git
/// activity is captured as metadata instead) and editor/Office temp files.
pub fn is_noise(path: &str) -> bool {
    let lower = path.replace('\\', "/").to_lowercase();
    if lower.split('/').any(|seg| seg == ".git") {
        return true;
    }
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    // `name` is already lowercase, so plain suffix checks are case-insensitive.
    name.starts_with("~$") || TEMP_SUFFIXES.iter().any(|s| name.ends_with(s))
}

/// Pairs rename halves across notifications.
#[derive(Debug, Default)]
pub struct RenamePairer {
    pending_from: Option<(String, Timestamp)>,
}

impl RenamePairer {
    /// Flush an unmatched "from" that is older than the pairing window.
    pub fn flush_stale(&mut self, now: Timestamp) -> Option<EventPayload> {
        match &self.pending_from {
            Some((_, since)) if now.millis_since(*since) > PAIR_WINDOW_MS => self
                .pending_from
                .take()
                .map(|(path, _)| EventPayload::FileChanged {
                    path,
                    change: FileChangeKind::Deleted,
                    previous_path: None,
                }),
            _ => None,
        }
    }
}

fn file_event(path: String, change: FileChangeKind, previous_path: Option<String>) -> EventPayload {
    EventPayload::FileChanged {
        path,
        change,
        previous_path,
    }
}

/// Translate one raw notification into zero or more payloads.
pub fn translate(
    kind: &EventKind,
    paths: &[PathBuf],
    at: Timestamp,
    pairer: &mut RenamePairer,
) -> Vec<EventPayload> {
    let mut out = Vec::new();
    let names: Vec<String> = paths.iter().map(|p| display_path(p)).collect();
    let is_to = matches!(kind, EventKind::Modify(ModifyKind::Name(RenameMode::To)));

    if let Some((from, since)) = pairer.pending_from.take() {
        match names.first() {
            Some(to) if is_to && at.millis_since(since) <= PAIR_WINDOW_MS => {
                out.push(file_event(to.clone(), FileChangeKind::Renamed, Some(from)));
                return out;
            }
            _ => out.push(file_event(from, FileChangeKind::Deleted, None)),
        }
    }

    let change = match kind {
        // A rename target without a source was moved in from outside.
        EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => {
            Some(FileChangeKind::Created)
        }
        EventKind::Remove(_) => Some(FileChangeKind::Deleted),
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            if let Some(p) = names.first() {
                pairer.pending_from = Some((p.clone(), at));
            }
            None
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => {
            if let [from, to, ..] = names.as_slice() {
                out.push(file_event(
                    to.clone(),
                    FileChangeKind::Renamed,
                    Some(from.clone()),
                ));
            }
            None
        }
        // Metadata-only changes (attributes, access times) are not activity.
        EventKind::Modify(ModifyKind::Metadata(_)) | EventKind::Access(_) | EventKind::Other => {
            None
        }
        EventKind::Modify(_) | EventKind::Any => Some(FileChangeKind::Modified),
    };
    if let Some(change) = change {
        out.extend(names.into_iter().map(|p| file_event(p, change, None)));
    }
    out
}

/// Suppresses repeated notifications for the same file within a window.
#[derive(Debug)]
pub struct FileDeduper {
    window_ms: i64,
    last: HashMap<(String, FileChangeKind), Timestamp>,
    created: HashMap<String, Timestamp>,
}

impl FileDeduper {
    pub fn new(window: Duration) -> Self {
        Self {
            window_ms: i64::try_from(window.as_millis()).unwrap_or(i64::MAX),
            last: HashMap::new(),
            created: HashMap::new(),
        }
    }

    /// Whether this change should be kept.
    pub fn admit(&mut self, at: Timestamp, path: &str, change: FileChangeKind) -> bool {
        let key = path.replace('\\', "/").to_lowercase();
        if self.last.len() > 10_000 {
            let cutoff = at.0.saturating_sub(self.window_ms);
            self.last.retain(|_, t| t.0 >= cutoff);
            self.created.retain(|_, t| t.0 >= cutoff);
        }
        if change == FileChangeKind::Modified
            && self
                .created
                .get(&key)
                .is_some_and(|t| at.millis_since(*t) <= self.window_ms)
        {
            return false; // "modified" right after "created" is the same act
        }
        if let Some(prev) = self.last.get(&(key.clone(), change))
            && at.millis_since(*prev) <= self.window_ms
        {
            return false;
        }
        self.last.insert((key.clone(), change), at);
        if change == FileChangeKind::Created {
            self.created.insert(key, at);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use notify::event::{CreateKind, DataChange, MetadataKind, RemoveKind};

    use super::*;

    fn paths(p: &[&str]) -> Vec<PathBuf> {
        p.iter().map(PathBuf::from).collect()
    }

    fn change_of(p: &EventPayload) -> (FileChangeKind, String, Option<String>) {
        match p {
            EventPayload::FileChanged {
                path,
                change,
                previous_path,
            } => (*change, path.clone(), previous_path.clone()),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn dedupes_bursts_within_window() {
        let mut d = FileDeduper::new(Duration::from_secs(2));
        assert!(d.admit(Timestamp(0), "C:/x/a.txt", FileChangeKind::Modified));
        assert!(!d.admit(Timestamp(500), "C:\\X\\A.txt", FileChangeKind::Modified));
        assert!(!d.admit(Timestamp(1_900), "c:/x/a.txt", FileChangeKind::Modified));
        assert!(d.admit(Timestamp(5_000), "c:/x/a.txt", FileChangeKind::Modified));
        assert!(
            d.admit(Timestamp(5_001), "c:/x/a.txt", FileChangeKind::Deleted),
            "different kind kept"
        );
    }

    #[test]
    fn modify_after_create_is_folded() {
        let mut d = FileDeduper::new(Duration::from_secs(2));
        assert!(d.admit(Timestamp(0), "C:/x/new.txt", FileChangeKind::Created));
        assert!(!d.admit(Timestamp(100), "C:/x/new.txt", FileChangeKind::Modified));
        assert!(d.admit(Timestamp(10_000), "C:/x/new.txt", FileChangeKind::Modified));
    }

    #[test]
    fn translates_basic_kinds() {
        let mut pairer = RenamePairer::default();
        let t = Timestamp(0);
        let created = translate(
            &EventKind::Create(CreateKind::File),
            &paths(&["C:/x/a"]),
            t,
            &mut pairer,
        );
        assert_eq!(change_of(&created[0]).0, FileChangeKind::Created);
        let modified = translate(
            &EventKind::Modify(ModifyKind::Data(DataChange::Any)),
            &paths(&["C:/x/a"]),
            t,
            &mut pairer,
        );
        assert_eq!(change_of(&modified[0]).0, FileChangeKind::Modified);
        let deleted = translate(
            &EventKind::Remove(RemoveKind::File),
            &paths(&["C:/x/a"]),
            t,
            &mut pairer,
        );
        assert_eq!(change_of(&deleted[0]).0, FileChangeKind::Deleted);
        let meta = translate(
            &EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
            &paths(&["C:/x/a"]),
            t,
            &mut pairer,
        );
        assert!(meta.is_empty());
    }

    #[test]
    fn pairs_windows_rename_halves() {
        let mut r = RenamePairer::default();
        let from = translate(
            &EventKind::Modify(ModifyKind::Name(RenameMode::From)),
            &paths(&["C:/x/old.txt"]),
            Timestamp(0),
            &mut r,
        );
        assert!(from.is_empty());
        let to = translate(
            &EventKind::Modify(ModifyKind::Name(RenameMode::To)),
            &paths(&["C:/x/new.txt"]),
            Timestamp(10),
            &mut r,
        );
        assert_eq!(
            change_of(&to[0]),
            (
                FileChangeKind::Renamed,
                "C:/x/new.txt".into(),
                Some("C:/x/old.txt".into())
            )
        );
    }

    #[test]
    fn unmatched_rename_from_becomes_delete() {
        let mut r = RenamePairer::default();
        translate(
            &EventKind::Modify(ModifyKind::Name(RenameMode::From)),
            &paths(&["C:/x/old.txt"]),
            Timestamp(0),
            &mut r,
        );
        let next = translate(
            &EventKind::Create(CreateKind::File),
            &paths(&["C:/x/b"]),
            Timestamp(5),
            &mut r,
        );
        assert_eq!(change_of(&next[0]).0, FileChangeKind::Deleted);
        assert_eq!(change_of(&next[1]).0, FileChangeKind::Created);

        let mut r = RenamePairer::default();
        translate(
            &EventKind::Modify(ModifyKind::Name(RenameMode::From)),
            &paths(&["C:/x/gone.txt"]),
            Timestamp(0),
            &mut r,
        );
        assert!(r.flush_stale(Timestamp(500)).is_none());
        let flushed = r.flush_stale(Timestamp(5_000)).unwrap();
        assert_eq!(change_of(&flushed).0, FileChangeKind::Deleted);
    }

    #[test]
    fn noise_filter() {
        assert!(is_noise("C:/repo/.git/index"));
        assert!(is_noise("C:\\docs\\~$report.docx"));
        assert!(is_noise("C:/x/file.tmp"));
        assert!(!is_noise("C:/x/report.docx"));
        assert!(!is_noise("C:/x/.gitignore"));
    }

    #[test]
    fn verbatim_prefix_is_stripped() {
        assert_eq!(display_path(Path::new(r"\\?\C:\x\a.txt")), r"C:\x\a.txt");
    }
}

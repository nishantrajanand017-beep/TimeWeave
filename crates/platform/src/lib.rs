//! Platform adapters.
//!
//! All operating-system-specific code lives behind [`PlatformAdapter`].
//! Higher layers (capture, screenshot) depend only on the trait, never on a
//! concrete OS module. Exactly one adapter is compiled per target:
//!
//! | target   | module          | status (Phase 1)                   |
//! |----------|-----------------|------------------------------------|
//! | Windows  | [`windows`]     | foreground window, idle, processes |
//! | macOS    | `unsupported`   | planned                            |
//! | Linux    | `unsupported`   | planned                            |
//!
//! Adapters must never read keystrokes, typed text, mouse movement,
//! clipboard, audio or camera input; these capabilities are intentionally
//! absent from the trait. [`PlatformAdapter::idle_duration`] exposes only
//! *how long ago* the last input happened, never what it was.

use std::sync::Arc;
use std::time::Duration;

use dtm_core::error::CoreResult;
use dtm_core::time::Timestamp;
use serde::{Deserialize, Serialize};

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(not(target_os = "windows"))]
pub mod unsupported;

/// The operating system family the binary was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsFamily {
    Windows,
    MacOs,
    Linux,
    Other,
}

impl OsFamily {
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Other
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::MacOs => "macOS",
            Self::Linux => "Linux",
            Self::Other => "Unknown",
        }
    }
}

/// A point-in-time view of the foreground window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForegroundWindow {
    /// Owning process id.
    pub pid: u32,
    /// Stable application identifier: lower-cased executable file name
    /// (`"unknown"` if the process cannot be inspected).
    pub app_id: String,
    /// Display name (file description from version info, else file stem).
    pub app_name: String,
    /// Full executable path when readable.
    pub exe_path: Option<String>,
    /// Window title; empty if the window has none or it is unreadable.
    pub title: String,
    /// When the owning process was created, if known.
    pub process_started_at: Option<Timestamp>,
}

/// Raw screen-capture output, before encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawImage {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 pixels.
    pub rgba: Vec<u8>,
}

/// A handle that can tell whether a specific process instance has exited.
/// Holding the handle prevents confusion with a later process that reuses
/// the same pid.
pub trait ProcessWatch: Send + std::fmt::Debug {
    fn has_exited(&self) -> bool;
}

/// Capabilities each OS adapter must provide.
pub trait PlatformAdapter: Send + Sync + std::fmt::Debug {
    /// Which OS this adapter serves.
    fn os(&self) -> OsFamily;

    /// Current foreground window, or `None` if no window has focus
    /// (e.g. the desktop or lock screen).
    fn foreground_window(&self) -> CoreResult<Option<ForegroundWindow>>;

    /// Top-level windows currently visible on screen (not minimized or
    /// hidden). Used only to check privacy rules before a user-requested
    /// screenshot; nothing from it is stored.
    fn visible_windows(&self) -> CoreResult<Vec<ForegroundWindow>>;

    /// Time since the last user input of any kind. Only the timestamp is
    /// observed — never the input itself.
    fn idle_duration(&self) -> CoreResult<Duration>;

    /// Start watching a process for exit. `None` if it cannot be opened
    /// (already gone, or access denied).
    fn watch_process(&self, pid: u32) -> Option<Box<dyn ProcessWatch>>;

    /// Capture the monitor containing `point` (physical pixels), or the
    /// primary monitor. Called only in response to an explicit user action —
    /// see `dtm-screenshot`. Never called on a timer.
    fn capture_screen(&self, point: Option<(i32, i32)>) -> CoreResult<RawImage>;
}

/// The adapter for the OS this binary targets.
pub fn current() -> Arc<dyn PlatformAdapter> {
    #[cfg(target_os = "windows")]
    {
        Arc::new(windows::WindowsAdapter::new())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Arc::new(unsupported::UnsupportedAdapter::new())
    }
}

/// Derive the stable application id from an executable path.
pub fn app_id_from_path(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .trim()
        .to_lowercase()
}

/// Fallback display name: file stem with the first letter upper-cased.
pub fn display_name_from_path(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem).trim();
    let mut chars = stem.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_adapter_matches_build_target() {
        assert_eq!(current().os(), OsFamily::current());
    }

    #[test]
    fn app_ids_are_lowercase_file_names() {
        assert_eq!(
            app_id_from_path("C:\\Program Files\\App\\App.EXE"),
            "app.exe"
        );
        assert_eq!(app_id_from_path("/usr/bin/tool"), "tool");
        assert_eq!(display_name_from_path("C:\\x\\notepad.exe"), "Notepad");
        assert_eq!(display_name_from_path(""), "");
    }
}

//! Privacy policy and the capture gate.
//!
//! Three layers:
//!
//! 1. [`PRODUCT_RULES`] — permanent, non-configurable guarantees. They are
//!    enforced structurally (the event contract and platform traits simply
//!    have no way to express keystrokes, clipboard, audio, etc.) and listed
//!    here so the UI can show them verbatim.
//! 2. [`PRIVATE_BROWSING_MARKERS`] — permanent title filters for private /
//!    incognito browser windows. Not user-removable.
//! 3. [`PrivacySettings`] — user-controlled: global pause, excluded apps,
//!    excluded window-title keywords, approved folders and excluded folders.
//!
//! Every event passes through [`PrivacyGate::evaluate`] *before* it reaches
//! processing or storage. Dropped events are discarded, never persisted.

pub mod paths;

use dtm_core::event::{ActivityEvent, EventPayload};
use serde::{Deserialize, Serialize};

/// A permanent product rule, shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ProductRule {
    pub id: &'static str,
    pub text: &'static str,
}

/// Permanent product rules. See `PRIVACY.md`.
pub const PRODUCT_RULES: &[ProductRule] = &[
    ProductRule {
        id: "local_only",
        text: "All activity data stays on this computer.",
    },
    ProductRule {
        id: "no_cloud",
        text: "No cloud database and no external AI APIs.",
    },
    ProductRule {
        id: "no_auto_screenshots",
        text: "Screenshots are taken only when you ask.",
    },
    ProductRule {
        id: "no_keylogging",
        text: "Keystrokes, typed text and mouse movements are never recorded.",
    },
    ProductRule {
        id: "no_clipboard",
        text: "The clipboard is never read.",
    },
    ProductRule {
        id: "no_audio_video",
        text: "No microphone or webcam recording.",
    },
    ProductRule {
        id: "no_private_browsing",
        text: "Private and incognito browser windows are never recorded.",
    },
    ProductRule {
        id: "scoped_files",
        text: "Only folders you explicitly approve are monitored; never a whole drive.",
    },
    ProductRule {
        id: "no_file_contents",
        text: "File contents are never read; only paths and the type of change.",
    },
    ProductRule {
        id: "user_control",
        text: "Capture can be paused, and apps, titles and folders excluded, at any time.",
    },
];

/// Case-insensitive window-title fragments that identify private browsing
/// windows (Chrome "Incognito", Edge "`InPrivate`", Firefox "Private Browsing",
/// Brave "(Private)"). Matching titles are never recorded.
pub const PRIVATE_BROWSING_MARKERS: &[&str] =
    &["incognito", "inprivate", "private browsing", "(private)"];

/// Application id of Google Chrome, the browser the extension runs in.
pub const CHROME_APP_ID: &str = "chrome.exe";

/// User-controlled privacy settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacySettings {
    /// Global pause. When true, every event except capture-state changes is dropped.
    pub paused: bool,
    /// Application ids (case-insensitive) whose activity is never recorded.
    pub excluded_apps: Vec<String>,
    /// Window-title substrings (case-insensitive) that cause an event to be dropped.
    pub excluded_title_keywords: Vec<String>,
    /// Folders the user approved for file monitoring. Empty = none.
    pub watched_roots: Vec<String>,
    /// Folders never monitored, even when inside an approved folder.
    pub excluded_folders: Vec<String>,
}

/// Outcome of evaluating an event against the privacy settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Drop(DropReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    Paused,
    ExcludedApp,
    ExcludedTitle,
    PrivateBrowsing,
    OutsideWatchedRoots,
    ExcludedFolder,
}

/// Applies [`PrivacySettings`] to events.
#[derive(Debug, Clone, Default)]
pub struct PrivacyGate {
    settings: PrivacySettings,
}

impl PrivacyGate {
    pub fn new(settings: PrivacySettings) -> Self {
        Self { settings }
    }

    pub fn settings(&self) -> &PrivacySettings {
        &self.settings
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.settings.paused = paused;
    }

    pub fn evaluate(&self, event: &ActivityEvent) -> Decision {
        // System events are always recorded so the timeline can show gaps honestly.
        if matches!(
            event.payload,
            EventPayload::CaptureStateChanged { .. } | EventPayload::IdleStateChanged { .. }
        ) {
            return Decision::Allow;
        }
        if self.settings.paused {
            return Decision::Drop(DropReason::Paused);
        }
        match &event.payload {
            EventPayload::AppFocused { app_id, title, .. }
            | EventPayload::WindowTitleChanged { app_id, title } => {
                self.check_window(app_id, title)
            }
            EventPayload::AppStarted { app_id, .. } | EventPayload::AppClosed { app_id } => {
                if self.is_excluded_app(app_id) {
                    Decision::Drop(DropReason::ExcludedApp)
                } else {
                    Decision::Allow
                }
            }
            EventPayload::FileChanged {
                path,
                previous_path,
                ..
            } => {
                let d = self.check_path(path);
                match (d, previous_path) {
                    // A rename *into* an approved folder from outside must not
                    // leak the outside path.
                    (Decision::Allow, Some(prev)) if self.check_path(prev) != Decision::Allow => {
                        Decision::Drop(DropReason::OutsideWatchedRoots)
                    }
                    _ => d,
                }
            }
            EventPayload::BrowserVisit { url, title } => self.check_browser(url, title),
            _ => Decision::Allow,
        }
    }

    /// Whether a path may be monitored (inside an approved folder and not
    /// inside an excluded one).
    pub fn check_path(&self, path: &str) -> Decision {
        if !self
            .settings
            .watched_roots
            .iter()
            .any(|root| paths::is_within(path, root))
        {
            return Decision::Drop(DropReason::OutsideWatchedRoots);
        }
        if self
            .settings
            .excluded_folders
            .iter()
            .any(|ex| paths::is_within(path, ex))
        {
            return Decision::Drop(DropReason::ExcludedFolder);
        }
        Decision::Allow
    }

    fn check_window(&self, app_id: &str, title: &str) -> Decision {
        if self.is_excluded_app(app_id) {
            Decision::Drop(DropReason::ExcludedApp)
        } else if is_private_title(title) {
            Decision::Drop(DropReason::PrivateBrowsing)
        } else if self.title_is_excluded(title) {
            Decision::Drop(DropReason::ExcludedTitle)
        } else {
            Decision::Allow
        }
    }

    /// Browser events come from the Chrome extension: they are dropped for
    /// private windows, when Chrome itself is an excluded application, or
    /// when an excluded keyword appears in the title or the URL.
    fn check_browser(&self, url: &str, title: &str) -> Decision {
        if is_private_title(title) {
            Decision::Drop(DropReason::PrivateBrowsing)
        } else if self.is_excluded_app(CHROME_APP_ID) {
            Decision::Drop(DropReason::ExcludedApp)
        } else if self.title_is_excluded(title) || self.title_is_excluded(url) {
            Decision::Drop(DropReason::ExcludedTitle)
        } else {
            Decision::Allow
        }
    }

    fn is_excluded_app(&self, app_id: &str) -> bool {
        self.settings
            .excluded_apps
            .iter()
            .any(|a| a.eq_ignore_ascii_case(app_id))
    }

    fn title_is_excluded(&self, title: &str) -> bool {
        let title = title.to_lowercase();
        self.settings
            .excluded_title_keywords
            .iter()
            .filter(|k| !k.trim().is_empty())
            .any(|k| title.contains(&k.to_lowercase()))
    }
}

/// Whether a window title belongs to a private-browsing window.
pub fn is_private_title(title: &str) -> bool {
    let title = title.to_lowercase();
    PRIVATE_BROWSING_MARKERS.iter().any(|m| title.contains(m))
}

#[cfg(test)]
mod tests {
    use dtm_core::event::{CaptureState, FileChangeKind};
    use dtm_core::time::Timestamp;

    use super::*;

    fn ev(payload: EventPayload) -> ActivityEvent {
        ActivityEvent::new("t", Timestamp(0), payload)
    }

    fn focus(app: &str, title: &str) -> ActivityEvent {
        ev(EventPayload::AppFocused {
            app_id: app.into(),
            app_name: app.into(),
            exe_path: None,
            title: title.into(),
        })
    }

    fn file(path: &str) -> ActivityEvent {
        ev(EventPayload::FileChanged {
            path: path.into(),
            change: FileChangeKind::Modified,
            previous_path: None,
        })
    }

    #[test]
    fn pause_drops_everything_but_system_events() {
        let gate = PrivacyGate::new(PrivacySettings {
            paused: true,
            ..Default::default()
        });
        assert_eq!(
            gate.evaluate(&focus("a.exe", "x")),
            Decision::Drop(DropReason::Paused)
        );
        let sys = ev(EventPayload::CaptureStateChanged {
            state: CaptureState::Paused,
        });
        assert_eq!(gate.evaluate(&sys), Decision::Allow);
        let idle = ev(EventPayload::IdleStateChanged { idle: true });
        assert_eq!(gate.evaluate(&idle), Decision::Allow);
    }

    #[test]
    fn excluded_apps_are_case_insensitive() {
        let gate = PrivacyGate::new(PrivacySettings {
            excluded_apps: vec!["Secret.EXE".into()],
            ..Default::default()
        });
        assert_eq!(
            gate.evaluate(&focus("secret.exe", "t")),
            Decision::Drop(DropReason::ExcludedApp)
        );
        assert_eq!(gate.evaluate(&focus("other.exe", "t")), Decision::Allow);
        let closed = ev(EventPayload::AppClosed {
            app_id: "secret.exe".into(),
        });
        assert_eq!(
            gate.evaluate(&closed),
            Decision::Drop(DropReason::ExcludedApp)
        );
    }

    #[test]
    fn excluded_title_keywords_apply_to_focus_and_title_changes() {
        let gate = PrivacyGate::new(PrivacySettings {
            excluded_title_keywords: vec!["confidential".into(), "  ".into()],
            ..Default::default()
        });
        let hit = ev(EventPayload::WindowTitleChanged {
            app_id: "x.exe".into(),
            title: "A CONFIDENTIAL report".into(),
        });
        assert_eq!(
            gate.evaluate(&hit),
            Decision::Drop(DropReason::ExcludedTitle)
        );
        assert_eq!(
            gate.evaluate(&focus("x.exe", "Confidential")),
            Decision::Drop(DropReason::ExcludedTitle)
        );
        assert_eq!(gate.evaluate(&focus("x.exe", "Notes")), Decision::Allow);
    }

    #[test]
    fn private_browsing_is_always_dropped() {
        let gate = PrivacyGate::default();
        for title in [
            "New Incognito tab - Google Chrome",
            "Page - [InPrivate] - Microsoft Edge",
            "Mozilla Firefox Private Browsing",
            "Example - Brave (Private)",
        ] {
            assert_eq!(
                gate.evaluate(&focus("browser.exe", title)),
                Decision::Drop(DropReason::PrivateBrowsing),
                "{title}"
            );
        }
        assert_eq!(
            gate.evaluate(&focus("browser.exe", "Docs - Google Chrome")),
            Decision::Allow
        );
    }

    #[test]
    fn files_require_an_approved_root() {
        let none = PrivacyGate::default();
        assert_eq!(
            none.evaluate(&file("C:/example/a.txt")),
            Decision::Drop(DropReason::OutsideWatchedRoots)
        );

        let gate = PrivacyGate::new(PrivacySettings {
            watched_roots: vec!["C:\\Example\\Projects\\".into()],
            ..Default::default()
        });
        assert_eq!(
            gate.evaluate(&file("c:/example/projects/a.txt")),
            Decision::Allow
        );
        // Sibling directory sharing a prefix must not match.
        assert_eq!(
            gate.evaluate(&file("C:/example/projects-old/a.txt")),
            Decision::Drop(DropReason::OutsideWatchedRoots)
        );
    }

    #[test]
    fn excluded_folders_win_over_approved_roots() {
        let gate = PrivacyGate::new(PrivacySettings {
            watched_roots: vec!["C:/example".into()],
            excluded_folders: vec!["C:/example/private".into()],
            ..Default::default()
        });
        assert_eq!(gate.evaluate(&file("C:/example/a.txt")), Decision::Allow);
        assert_eq!(
            gate.evaluate(&file("C:/example/private/b.txt")),
            Decision::Drop(DropReason::ExcludedFolder)
        );
    }

    #[test]
    fn rename_from_outside_is_dropped() {
        let gate = PrivacyGate::new(PrivacySettings {
            watched_roots: vec!["C:/example".into()],
            ..Default::default()
        });
        let e = ev(EventPayload::FileChanged {
            path: "C:/example/a.txt".into(),
            change: FileChangeKind::Renamed,
            previous_path: Some("C:/elsewhere/a.txt".into()),
        });
        assert_eq!(
            gate.evaluate(&e),
            Decision::Drop(DropReason::OutsideWatchedRoots)
        );
    }

    #[test]
    fn browser_visits_respect_private_windows_excluded_chrome_and_keywords() {
        let visit = |url: &str, title: &str| {
            ev(EventPayload::BrowserVisit {
                url: url.into(),
                title: title.into(),
            })
        };
        let gate = PrivacyGate::new(PrivacySettings {
            excluded_title_keywords: vec!["bank".into()],
            ..Default::default()
        });
        assert_eq!(
            gate.evaluate(&visit("https://example.com/", "Docs")),
            Decision::Allow
        );
        assert_eq!(
            gate.evaluate(&visit("https://example.com/", "New Incognito tab")),
            Decision::Drop(DropReason::PrivateBrowsing)
        );
        assert_eq!(
            gate.evaluate(&visit("https://mybank.example/", "Home")),
            Decision::Drop(DropReason::ExcludedTitle),
            "keywords also match the URL"
        );
        let no_chrome = PrivacyGate::new(PrivacySettings {
            excluded_apps: vec!["Chrome.exe".into()],
            ..Default::default()
        });
        assert_eq!(
            no_chrome.evaluate(&visit("https://example.com/", "Docs")),
            Decision::Drop(DropReason::ExcludedApp)
        );
        let paused = PrivacyGate::new(PrivacySettings {
            paused: true,
            ..Default::default()
        });
        assert_eq!(
            paused.evaluate(&visit("https://example.com/", "Docs")),
            Decision::Drop(DropReason::Paused)
        );
    }
}

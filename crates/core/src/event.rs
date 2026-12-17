//! Activity-event contract (schema version 2).
//!
//! This is the in-process shape in which captured activity flows from
//! collectors → privacy gate → processing. It is mirrored by
//! `src/contracts/events.ts` and pinned by the shared fixture in
//! `contracts/fixtures/`. Any incompatible change must bump
//! [`EVENT_SCHEMA_VERSION`] and update the TypeScript mirror and fixtures in
//! the same commit.
//!
//! Note what is deliberately *absent*: there are no variants for keystrokes,
//! typed text, clipboard contents, mouse movement, audio, webcam or automatic
//! screenshots. Adding such a variant would violate `PRIVACY.md`.
//!
//! Version history:
//! * v1 (Phase 0) — initial contract.
//! * v2 (Phase 1) — `AppFocused` gained `title`/`exe_path`; added
//!   `AppStarted`, `AppClosed`, `IdleStateChanged`, `GitBranchChanged`;
//!   `GitCommit` gained `branch` and `committed_at`.

use serde::{Deserialize, Serialize};

use crate::time::Timestamp;

/// Current version of the event contract.
pub const EVENT_SCHEMA_VERSION: u16 = 2;

/// Which collector produced the event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventSource {
    /// Foreground application / window tracking.
    Window,
    /// User-approved folder monitoring.
    FileSystem,
    /// User-initiated screenshot.
    Screenshot,
    /// Git metadata of registered projects.
    Git,
    /// Companion browser extension.
    Browser,
    /// The application itself (capture state, idle state).
    System,
}

/// Kind of file-system change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChangeKind {
    Created,
    Modified,
    Deleted,
    Renamed,
}

impl FileChangeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Modified => "modified",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "created" => Some(Self::Created),
            "modified" => Some(Self::Modified),
            "deleted" => Some(Self::Deleted),
            "renamed" => Some(Self::Renamed),
            _ => None,
        }
    }
}

/// Capture lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureState {
    Running,
    Paused,
    Stopped,
}

/// Event-specific data. Tagged as `{ "type": ..., "data": { ... } }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum EventPayload {
    /// A different application (or a different window of an application)
    /// came to the foreground.
    AppFocused {
        /// Stable application identifier: lower-cased executable file name.
        app_id: String,
        /// Human-readable application name.
        app_name: String,
        /// Full executable path, when the OS allows reading it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exe_path: Option<String>,
        /// Window title (may be empty).
        title: String,
    },
    /// The foreground window's title changed within the same application.
    WindowTitleChanged { app_id: String, title: String },
    /// A process was launched while capture was running and then focused.
    AppStarted { app_id: String, app_name: String },
    /// A previously focused process exited.
    AppClosed { app_id: String },
    /// A file inside a user-approved folder changed. Only the path is known;
    /// file contents are never read.
    FileChanged {
        path: String,
        change: FileChangeKind,
        /// Previous path, for renames only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous_path: Option<String>,
    },
    /// The user explicitly captured a screenshot.
    ScreenshotCaptured { screenshot_id: String },
    /// A commit exists in a registered project's repository.
    GitCommit {
        repository: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        commit: String,
        committed_at: Timestamp,
        /// First line of the commit message.
        summary: String,
    },
    /// The checked-out branch of a registered repository changed.
    GitBranchChanged { repository: String, branch: String },
    /// The browser extension reported a page visit.
    BrowserVisit { url: String, title: String },
    /// Capture was started, paused, resumed or stopped.
    CaptureStateChanged { state: CaptureState },
    /// The computer became idle (`idle = true`, `occurred_at` = when input
    /// stopped) or active again. Derived from the OS "last input" timestamp
    /// only — no input content is ever observed.
    IdleStateChanged { idle: bool },
}

impl EventPayload {
    /// The collector that is allowed to emit this payload.
    pub const fn source(&self) -> EventSource {
        match self {
            Self::AppFocused { .. }
            | Self::WindowTitleChanged { .. }
            | Self::AppStarted { .. }
            | Self::AppClosed { .. } => EventSource::Window,
            Self::FileChanged { .. } => EventSource::FileSystem,
            Self::ScreenshotCaptured { .. } => EventSource::Screenshot,
            Self::GitCommit { .. } | Self::GitBranchChanged { .. } => EventSource::Git,
            Self::BrowserVisit { .. } => EventSource::Browser,
            Self::CaptureStateChanged { .. } | Self::IdleStateChanged { .. } => EventSource::System,
        }
    }
}

/// One immutable activity observation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityEvent {
    /// Contract version this record was written with.
    pub schema_version: u16,
    /// Unique event id (opaque string, see [`crate::id::next_event_id`]).
    pub id: String,
    /// When the activity happened (UTC ms).
    pub occurred_at: Timestamp,
    /// Producing collector. Must equal `payload.source()`.
    pub source: EventSource,
    /// Event data.
    pub payload: EventPayload,
}

impl ActivityEvent {
    /// Build an event with the current schema version and a source derived
    /// from the payload, so the two can never disagree.
    pub fn new(id: impl Into<String>, occurred_at: Timestamp, payload: EventPayload) -> Self {
        Self {
            schema_version: EVENT_SCHEMA_VERSION,
            id: id.into(),
            occurred_at,
            source: payload.source(),
            payload,
        }
    }

    /// Build an event with a fresh process-unique id.
    pub fn now_with(occurred_at: Timestamp, payload: EventPayload) -> Self {
        Self::new(crate::id::next_event_id(), occurred_at, payload)
    }

    /// Structural consistency check.
    pub fn is_consistent(&self) -> bool {
        self.schema_version == EVENT_SCHEMA_VERSION
            && !self.id.is_empty()
            && self.source == self.payload.source()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fixture shared with the TypeScript test-suite. Values are obviously
    /// synthetic placeholders, not real activity.
    const FIXTURE: &str = include_str!("../../../contracts/fixtures/activity_event.v2.json");

    #[test]
    fn fixture_round_trips() {
        let events: Vec<ActivityEvent> = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(events.len(), 11, "one fixture per payload type");
        for event in &events {
            assert!(
                event.is_consistent(),
                "inconsistent fixture event {}",
                event.id
            );
        }
        let reencoded = serde_json::to_value(&events).unwrap();
        let original: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(reencoded, original);
    }

    #[test]
    fn constructor_derives_source() {
        let event = ActivityEvent::new(
            "evt-1",
            Timestamp(0),
            EventPayload::CaptureStateChanged {
                state: CaptureState::Paused,
            },
        );
        assert_eq!(event.source, EventSource::System);
        assert!(event.is_consistent());
    }

    #[test]
    fn mismatched_source_is_inconsistent() {
        let mut event = ActivityEvent::new(
            "evt-2",
            Timestamp(0),
            EventPayload::ScreenshotCaptured {
                screenshot_id: "shot-1".into(),
            },
        );
        event.source = EventSource::Window;
        assert!(!event.is_consistent());
    }

    #[test]
    fn file_change_kind_round_trips() {
        for kind in [
            FileChangeKind::Created,
            FileChangeKind::Modified,
            FileChangeKind::Deleted,
            FileChangeKind::Renamed,
        ] {
            assert_eq!(FileChangeKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(FileChangeKind::parse("other"), None);
    }
}

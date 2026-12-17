//! Stored-record contracts returned to the frontend.
//!
//! These are read models of rows in the local database. They are mirrored in
//! `src/contracts/records.ts`.

use serde::{Deserialize, Serialize};

use crate::time::Timestamp;

/// A period during which one window of one application was in the foreground.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityRecord {
    pub id: i64,
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub started_at: Timestamp,
    /// `None` while the activity is still in progress.
    pub ended_at: Option<Timestamp>,
    /// Why the activity ended (`switched`, `idle`, `paused`, `stopped`, `interrupted`).
    pub end_reason: Option<String>,
    pub session_id: i64,
    pub project_id: Option<i64>,
    pub project_name: Option<String>,
}

/// An application seen in the foreground at least once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationRecord {
    pub id: i64,
    pub app_id: String,
    pub display_name: String,
    pub exe_path: Option<String>,
    pub first_seen_at: Timestamp,
}

/// A contiguous period of activity, split by inactivity gaps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: i64,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub end_reason: Option<String>,
}

/// A file change in an approved folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEventRecord {
    pub id: i64,
    pub occurred_at: Timestamp,
    pub path: String,
    pub previous_path: Option<String>,
    pub change: String,
    pub project_id: Option<i64>,
    pub project_name: Option<String>,
}

/// Git metadata observed in a registered project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitEventRecord {
    pub id: i64,
    pub project_id: i64,
    pub project_name: String,
    /// `commit` or `branch_changed`.
    pub kind: String,
    pub branch: Option<String>,
    pub commit_hash: Option<String>,
    pub committed_at: Option<Timestamp>,
    pub summary: Option<String>,
    pub observed_at: Timestamp,
}

/// A registered project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRecord {
    pub id: i64,
    pub name: String,
    pub root_path: String,
    pub git_path: Option<String>,
    pub created_at: Timestamp,
}

/// Where a page of activities continues (keyset pagination on start time, id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityCursor {
    pub started_at: Timestamp,
    pub id: i64,
}

/// One page of activities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityPage {
    pub items: Vec<ActivityRecord>,
    /// Pass back to get the next page; `None` when there are no more.
    pub next_cursor: Option<ActivityCursor>,
}

/// Time spent in one application within a bucket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppShare {
    pub app_id: String,
    pub app_name: String,
    pub active_ms: i64,
}

/// Aggregated activity in `[start, end)` (week and month views).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityBucket {
    pub start: Timestamp,
    pub end: Timestamp,
    /// Foreground time recorded inside the bucket.
    pub active_ms: i64,
    /// Activities overlapping the bucket.
    pub activity_count: i64,
    /// Applications by time inside the bucket, largest first (at most 3).
    pub top_apps: Vec<AppShare>,
}

/// A session with totals, for grouping and filtering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: i64,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub end_reason: Option<String>,
    pub activity_count: i64,
    pub active_ms: i64,
}

/// A page visit or tab switch reported by the browser extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserEventRecord {
    pub id: i64,
    pub occurred_at: Timestamp,
    /// `navigation` or `activation`.
    pub kind: String,
    /// Scheme, host and path only (query and fragment are never stored).
    pub url: String,
    pub domain: String,
    pub title: String,
    pub browser: String,
    pub session_id: Option<i64>,
    pub activity_id: Option<i64>,
}

/// A user-taken screenshot (the image is a file in the data folder).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenshotRecord {
    pub id: i64,
    pub captured_at: Timestamp,
    pub width: i64,
    pub height: i64,
    pub session_id: Option<i64>,
    pub activity_id: Option<i64>,
    /// Application and title of the linked activity, when there is one.
    pub app_name: Option<String>,
    pub title: Option<String>,
}

/// Everything known about one activity, for the detail panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityDetail {
    pub activity: ActivityRecord,
    pub exe_path: Option<String>,
    pub session: SessionRecord,
    /// 1-based position of the activity within its session.
    pub session_index: i64,
    pub session_count: i64,
    pub previous_id: Option<i64>,
    pub next_id: Option<i64>,
    /// Recorded while the activity was in the foreground.
    pub file_events: Vec<FileEventRecord>,
    pub browser_events: Vec<BrowserEventRecord>,
    pub screenshots: Vec<ScreenshotRecord>,
}

/// Kinds of user-controlled privacy rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleKind {
    /// A folder approved for file monitoring.
    WatchFolder,
    /// A folder never monitored, even inside an approved folder.
    ExcludeFolder,
    /// An application (by `app_id`) never recorded.
    ExcludeApp,
    /// Window titles containing this text are never recorded.
    ExcludeTitle,
}

impl RuleKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WatchFolder => "watch_folder",
            Self::ExcludeFolder => "exclude_folder",
            Self::ExcludeApp => "exclude_app",
            Self::ExcludeTitle => "exclude_title",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "watch_folder" => Some(Self::WatchFolder),
            "exclude_folder" => Some(Self::ExcludeFolder),
            "exclude_app" => Some(Self::ExcludeApp),
            "exclude_title" => Some(Self::ExcludeTitle),
            _ => None,
        }
    }
}

/// A stored user privacy rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyRuleRecord {
    pub id: i64,
    pub kind: RuleKind,
    pub value: String,
    /// Disabled rules are kept but not applied (e.g. a paused folder).
    pub enabled: bool,
    pub created_at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_kind_round_trips() {
        for k in [
            RuleKind::WatchFolder,
            RuleKind::ExcludeFolder,
            RuleKind::ExcludeApp,
            RuleKind::ExcludeTitle,
        ] {
            assert_eq!(RuleKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(RuleKind::parse("nope"), None);
    }
}

// ---- Analytics -------------------------------------------------------------

/// Totals for an analytics range. All durations are measured from stored
/// activity start and end times, with overlaps counted once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalyticsTotals {
    /// Measured foreground time (idle time is not part of any activity).
    pub active_ms: i64,
    /// Part of `active_ms` from activities still open, counted up to now.
    pub in_progress_ms: i64,
    /// Time after an activity ended because the user went idle, until the
    /// next activity of the same session (identifiable idle time).
    pub idle_ms: i64,
    /// Overlapping time removed so it is not counted twice.
    pub overlap_removed_ms: i64,
    pub activity_count: i64,
    pub session_count: i64,
    pub app_count: i64,
}

/// One local day: active time in total and per hour of the day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayUsage {
    pub start: Timestamp,
    pub end: Timestamp,
    pub active_ms: i64,
    /// 24 values; on a 25-hour day the extra hour is added to the last one.
    pub hours: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppUsage {
    pub app_id: String,
    pub app_name: String,
    pub active_ms: i64,
    pub activity_count: i64,
    pub last_seen_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectUsage {
    /// `None` for time not linked to a registered project.
    pub project_id: Option<i64>,
    pub project_name: Option<String>,
    pub active_ms: i64,
}

/// Browser pages per domain. `visits` is counted; `estimated_ms` is an
/// estimate (time until the next page or the end of the browser activity).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainUsage {
    pub domain: String,
    pub visits: i64,
    pub estimated_ms: i64,
    pub last_visit_at: Timestamp,
}

/// Sessions whose measured active time falls in `[min_ms, max_ms)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionBin {
    pub min_ms: i64,
    pub max_ms: Option<i64>,
    pub sessions: i64,
    /// Most recent session in the bin, to open it on the timeline.
    pub latest_session_id: Option<i64>,
    pub latest_started_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalyticsReport {
    pub start: Timestamp,
    pub end: Timestamp,
    pub totals: AnalyticsTotals,
    pub days: Vec<DayUsage>,
    pub apps: Vec<AppUsage>,
    pub projects: Vec<ProjectUsage>,
    pub domains: Vec<DomainUsage>,
    pub session_bins: Vec<SessionBin>,
}

// ---- Knowledge Graph -------------------------------------------------------

/// Entity category of a node in the Knowledge Graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphNodeKind {
    Application,
    Project,
    Website,
    Page,
    Search,
    File,
    Folder,
    Session,
    Activity,
}

/// Relationship kind between two Knowledge Graph nodes, backed by stored records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphEdgeKind {
    UsedInSession,
    RecordedActivity,
    WorkedOnProject,
    VisitedWebsite,
    VisitedPage,
    SearchedOn,
    ContainsFolder,
    ContainsFile,
    ModifiedInSession,
}

/// Key-value metadata pair for a Knowledge Graph node's detail panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphMeta {
    pub key: String,
    pub value: String,
}

/// A node in the Knowledge Graph, derived solely from stored SQLite records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    pub kind: GraphNodeKind,
    pub label: String,
    pub subtitle: Option<String>,
    pub app_id: Option<String>,
    pub timestamp: Option<Timestamp>,
    pub activity_id: Option<i64>,
    pub session_id: Option<i64>,
    pub project_id: Option<i64>,
    pub count: i64,
    pub active_ms: i64,
    pub expandable: bool,
    pub metadata: Vec<GraphMeta>,
}

/// An edge in the Knowledge Graph, created only when backed by stored records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub kind: GraphEdgeKind,
    pub label: String,
    pub weight: i64,
}

/// Total stored counts per category in the queried range (before graph limits).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphCategoryCounts {
    pub applications: i64,
    pub projects: i64,
    pub websites: i64,
    pub pages: i64,
    pub searches: i64,
    pub files: i64,
    pub folders: i64,
    pub sessions: i64,
    pub activities: i64,
}

/// Bounded Knowledge Graph payload returned to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub counts: GraphCategoryCounts,
    pub truncated: bool,
}

//! Timeline queries: validated wrappers over `dtm_storage` read models.

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::records::{
    ActivityBucket, ActivityCursor, ActivityDetail, ActivityPage, AnalyticsReport,
    BrowserEventRecord, SessionSummary,
};
use dtm_core::time::Timestamp;
use dtm_core::validation;
use dtm_storage::{ActivityFilter, SortOrder};
use serde::{Deserialize, Serialize};

use crate::{MAX_RANGE_MS, Runtime, id, limit, lock};

/// Largest page of activities per request.
pub const MAX_PAGE: i64 = 1_000;
/// Most bucket edges per request (e.g. 7 days × 24 hours + 1).
pub const MAX_BOUNDARIES: usize = 1_001;
/// Most local days in one analytics request (a year, leap year included).
pub const MAX_ANALYTICS_DAYS: usize = 366;
/// Longest search text.
pub const MAX_SEARCH_CHARS: usize = 200;

/// Filter sent by the frontend. Range is optional (search across all time)
/// but `start` and `end` come together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ActivityQuery {
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub app_id: Option<String>,
    pub project_id: Option<i64>,
    pub session_id: Option<i64>,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    Oldest,
    Newest,
}

impl ActivityQuery {
    pub(crate) fn validate(&self) -> CoreResult<ActivityFilter> {
        let (start, end) = match (self.start, self.end) {
            (Some(s), Some(e)) => {
                let (s, e) = validation::time_range(s, e, MAX_RANGE_MS)?;
                (Some(Timestamp(s)), Some(Timestamp(e)))
            }
            (None, None) => (None, None),
            _ => {
                return Err(CoreError::invalid(
                    "start",
                    "give both start and end, or neither",
                ));
            }
        };
        let app_id = self
            .app_id
            .as_deref()
            .map(|a| validation::bounded_text("app_id", a, 260))
            .transpose()?
            .filter(|a| !a.is_empty())
            .map(|a| a.to_lowercase());
        let text = self
            .text
            .as_deref()
            .map(|t| validation::bounded_text("text", t, MAX_SEARCH_CHARS))
            .transpose()?
            .filter(|t| !t.trim().is_empty());
        Ok(ActivityFilter {
            start,
            end,
            app_id,
            project_id: self.project_id.map(|p| id("project_id", p)).transpose()?,
            session_id: self.session_id.map(|s| id("session_id", s)).transpose()?,
            text,
            any_word: false,
        })
    }
}

impl Runtime {
    /// One page of activities matching `query`.
    pub fn query_activities(
        &self,
        query: &ActivityQuery,
        order: Order,
        after: Option<ActivityCursor>,
        limit_value: i64,
    ) -> CoreResult<ActivityPage> {
        let filter = query.validate()?;
        let n = u32::try_from(validation::in_range("limit", limit_value, 1, MAX_PAGE)?)
            .map_err(|_| CoreError::invalid("limit", "out of range"))?;
        if let Some(c) = after {
            id("cursor", c.id)?;
        }
        let order = match order {
            Order::Oldest => SortOrder::OldestFirst,
            Order::Newest => SortOrder::NewestFirst,
        };
        lock(&self.db).query_activities(&filter, order, after, n)
    }

    /// Foreground time per bucket between consecutive `boundaries`.
    pub fn activity_buckets(
        &self,
        boundaries: &[i64],
        query: &ActivityQuery,
    ) -> CoreResult<Vec<ActivityBucket>> {
        if boundaries.len() < 2 || boundaries.len() > MAX_BOUNDARIES {
            return Err(CoreError::invalid(
                "boundaries",
                format!("give between 2 and {MAX_BOUNDARIES} bucket edges"),
            ));
        }
        if boundaries.windows(2).any(|w| w[1] <= w[0]) || boundaries[0] < 0 {
            return Err(CoreError::invalid("boundaries", "must be increasing"));
        }
        let span = boundaries[boundaries.len() - 1] - boundaries[0];
        if span > MAX_RANGE_MS {
            return Err(CoreError::invalid("boundaries", "range too long"));
        }
        let filter = ActivityQuery {
            start: None,
            end: None,
            ..query.clone()
        }
        .validate()?;
        let edges: Vec<Timestamp> = boundaries.iter().copied().map(Timestamp).collect();
        lock(&self.db).activity_buckets(&edges, &filter, Timestamp::now())
    }

    /// Usage analytics over local days. `day_edges` are the local midnights
    /// bounding each day (n + 1 edges for n days), chosen by the frontend so
    /// days follow the user's time zone.
    pub fn analytics(
        &self,
        day_edges: &[i64],
        query: &ActivityQuery,
    ) -> CoreResult<AnalyticsReport> {
        if day_edges.len() < 2 || day_edges.len() > MAX_ANALYTICS_DAYS + 1 {
            return Err(CoreError::invalid(
                "day_edges",
                format!("give between 1 and {MAX_ANALYTICS_DAYS} days"),
            ));
        }
        // Local days are 23 to 25 hours long.
        let ok = day_edges[0] >= 0
            && day_edges
                .windows(2)
                .all(|w| (23 * 3_600_000..=25 * 3_600_000).contains(&(w[1] - w[0])));
        if !ok {
            return Err(CoreError::invalid(
                "day_edges",
                "must be consecutive local midnights",
            ));
        }
        let filter = ActivityQuery {
            start: None,
            end: None,
            ..query.clone()
        }
        .validate()?;
        let edges: Vec<Timestamp> = day_edges.iter().copied().map(Timestamp).collect();
        lock(&self.db).analytics(&edges, &filter, Timestamp::now())
    }

    /// Sessions overlapping `[start, end)`.
    pub fn sessions(&self, start: i64, end: i64) -> CoreResult<Vec<SessionSummary>> {
        let (start, end) = validation::time_range(start, end, MAX_RANGE_MS)?;
        lock(&self.db).session_summaries(Timestamp(start), Timestamp(end), Timestamp::now())
    }

    pub fn activity_detail(&self, activity_id: i64) -> CoreResult<ActivityDetail> {
        let activity_id = id("id", activity_id)?;
        lock(&self.db)
            .activity_detail(activity_id, Timestamp::now())?
            .ok_or_else(|| CoreError::invalid("id", "no such activity"))
    }

    pub fn browser_events(
        &self,
        start: i64,
        end: i64,
        limit_value: i64,
    ) -> CoreResult<Vec<BrowserEventRecord>> {
        let (start, end) = validation::time_range(start, end, MAX_RANGE_MS)?;
        let n = limit(limit_value)?;
        lock(&self.db).browser_events_in_range(Timestamp(start), Timestamp(end), n)
    }
}

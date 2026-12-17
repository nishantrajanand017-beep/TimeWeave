//! Timeline queries (day, week and month views, filters, details).

use dtm_core::records::{
    ActivityBucket, ActivityCursor, ActivityDetail, ActivityPage, AnalyticsReport,
    BrowserEventRecord, SessionSummary,
};
use dtm_runtime::{ActivityQuery, Order};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command]
pub fn query_activities(
    state: State<'_, AppState>,
    filter: ActivityQuery,
    order: Order,
    after: Option<ActivityCursor>,
    limit: i64,
) -> CommandResult<ActivityPage> {
    Ok(state
        .runtime()?
        .query_activities(&filter, order, after, limit)?)
}

#[tauri::command]
pub fn get_activity_buckets(
    state: State<'_, AppState>,
    boundaries: Vec<i64>,
    filter: ActivityQuery,
) -> CommandResult<Vec<ActivityBucket>> {
    Ok(state.runtime()?.activity_buckets(&boundaries, &filter)?)
}

#[tauri::command]
pub fn get_sessions(
    state: State<'_, AppState>,
    start: i64,
    end: i64,
) -> CommandResult<Vec<SessionSummary>> {
    Ok(state.runtime()?.sessions(start, end)?)
}

#[tauri::command]
pub fn get_activity_detail(state: State<'_, AppState>, id: i64) -> CommandResult<ActivityDetail> {
    Ok(state.runtime()?.activity_detail(id)?)
}

#[tauri::command]
pub fn get_browser_events(
    state: State<'_, AppState>,
    start: i64,
    end: i64,
    limit: i64,
) -> CommandResult<Vec<BrowserEventRecord>> {
    Ok(state.runtime()?.browser_events(start, end, limit)?)
}

/// Usage analytics over local days (see `Runtime::analytics`).
#[tauri::command]
pub fn get_analytics(
    state: State<'_, AppState>,
    day_edges: Vec<i64>,
    filter: ActivityQuery,
) -> CommandResult<AnalyticsReport> {
    Ok(state.runtime()?.analytics(&day_edges, &filter)?)
}

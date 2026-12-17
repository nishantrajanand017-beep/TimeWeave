//! Usage analytics computed from stored activities and browser events.
//!
//! Rules:
//! - Only stored records are used; nothing is estimated except where a field
//!   says so (`DomainUsage::estimated_ms`, `AnalyticsTotals::in_progress_ms`).
//! - Activities are clipped to the range and to each other: if two stored
//!   activities overlap (which the recorder does not produce, but imported or
//!   recovered data could), the overlap is counted once.
//! - Idle time is never part of an activity; identifiable idle gaps are
//!   reported separately.

use std::collections::{HashMap, HashSet};

use dtm_core::error::CoreResult;
use dtm_core::records::{
    AnalyticsReport, AnalyticsTotals, AppUsage, DayUsage, DomainUsage, ProjectUsage, SessionBin,
};
use dtm_core::time::Timestamp;
use rusqlite::params_from_iter;
use rusqlite::types::Value;

use crate::timeline::ActivityFilter;
use crate::{Database, db_err};

const HOUR_MS: i64 = 3_600_000;
const MIN_MS: i64 = 60_000;

/// Session histogram edges: under 5 min, 5–15, 15–30, 30–60 min, 1–2 h, 2 h+.
pub const SESSION_BIN_EDGES_MS: [i64; 5] =
    [5 * MIN_MS, 15 * MIN_MS, 30 * MIN_MS, HOUR_MS, 2 * HOUR_MS];

struct Row {
    id: i64,
    session_id: i64,
    started: i64,
    ended: Option<i64>,
    end_reason: Option<String>,
    app_key: String,
    app_name: String,
    project_id: Option<i64>,
    project_name: Option<String>,
}

/// Add `[s, e)` to the per-day and per-hour totals. `days` edges are local
/// midnights chosen by the caller.
fn spread(days: &mut [DayUsage], s: i64, e: i64) {
    let first = days.partition_point(|d| d.end.0 <= s);
    for day in days.iter_mut().skip(first) {
        if day.start.0 >= e {
            break;
        }
        let ds = s.max(day.start.0);
        let de = e.min(day.end.0);
        if de <= ds {
            continue;
        }
        day.active_ms += de - ds;
        let mut t = ds;
        while t < de {
            let hour = usize::try_from(((t - day.start.0) / HOUR_MS).clamp(0, 23)).unwrap_or(23);
            let hour_end = if hour == 23 {
                de
            } else {
                day.start.0 + (i64::try_from(hour).unwrap_or(23) + 1) * HOUR_MS
            };
            let chunk_end = hour_end.min(de);
            day.hours[hour] += chunk_end - t;
            t = chunk_end;
        }
    }
}

impl Database {
    /// Analytics over the local days given by `day_edges` (n + 1 edges for
    /// n days, strictly increasing — validated by the caller).
    #[allow(
        clippy::too_many_lines,
        reason = "one pass over the rows, kept together"
    )]
    pub fn analytics(
        &self,
        day_edges: &[Timestamp],
        filter: &ActivityFilter,
        now: Timestamp,
    ) -> CoreResult<AnalyticsReport> {
        let (Some(&start), Some(&end)) = (day_edges.first(), day_edges.last()) else {
            return Ok(AnalyticsReport {
                start: now,
                end: now,
                totals: AnalyticsTotals::default(),
                days: Vec::new(),
                apps: Vec::new(),
                projects: Vec::new(),
                domains: Vec::new(),
                session_bins: Vec::new(),
            });
        };
        let mut days: Vec<DayUsage> = day_edges
            .windows(2)
            .map(|w| DayUsage {
                start: w[0],
                end: w[1],
                active_ms: 0,
                hours: vec![0; 24],
            })
            .collect();

        let filter = ActivityFilter {
            start: Some(start),
            end: Some(end),
            ..filter.clone()
        };
        let (sql_where, values) = self.filter_sql(&filter);
        let sql = format!(
            "SELECT a.id, a.session_id, a.started_at, a.ended_at, a.end_reason, \
                    ap.app_key, ap.display_name, a.project_id, p.name \
             FROM activities a \
             JOIN applications ap ON ap.id = a.application_id \
             LEFT JOIN projects p ON p.id = a.project_id \
             WHERE {sql_where} ORDER BY a.started_at, a.id"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows: Vec<Row> = stmt
            .query_map(params_from_iter(values), |r| {
                Ok(Row {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    started: r.get(2)?,
                    ended: r.get(3)?,
                    end_reason: r.get(4)?,
                    app_key: r.get(5)?,
                    app_name: r.get(6)?,
                    project_id: r.get(7)?,
                    project_name: r.get(8)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;

        let mut totals = AnalyticsTotals::default();
        let mut apps: HashMap<String, AppUsage> = HashMap::new();
        let mut projects: HashMap<Option<i64>, ProjectUsage> = HashMap::new();
        let mut per_session: HashMap<i64, (i64, i64)> = HashMap::new(); // active, started
        // Measured (clipped, de-overlapped) end of each activity, for domains.
        let mut activity_end: HashMap<i64, i64> = HashMap::new();
        let mut cursor = i64::MIN;
        let mut next_in_session: HashMap<i64, usize> = HashMap::new();
        let mut idle_after: Vec<(usize, i64)> = Vec::new();

        for (i, r) in rows.iter().enumerate() {
            let raw_end = r.ended.unwrap_or(now.0).max(r.started);
            let s0 = r.started.max(start.0);
            let e = raw_end.min(end.0);
            let s = s0.max(cursor);
            if s0 < cursor {
                totals.overlap_removed_ms += cursor.min(e) - s0;
            }
            totals.activity_count += 1;
            activity_end.insert(r.id, e.max(s0));
            if let Some(&prev) = next_in_session.get(&r.session_id) {
                idle_after.push((prev, r.started));
            }
            next_in_session.insert(r.session_id, i);

            let session = per_session.entry(r.session_id).or_insert((0, r.started));
            session.1 = session.1.min(r.started);
            let app = apps.entry(r.app_key.clone()).or_insert_with(|| AppUsage {
                app_id: r.app_key.clone(),
                app_name: r.app_name.clone(),
                active_ms: 0,
                activity_count: 0,
                last_seen_at: Timestamp(r.started),
            });
            app.activity_count += 1;
            app.last_seen_at = Timestamp(app.last_seen_at.0.max(r.started));
            projects
                .entry(r.project_id)
                .or_insert_with(|| ProjectUsage {
                    project_id: r.project_id,
                    project_name: r.project_name.clone(),
                    active_ms: 0,
                });
            if e <= s {
                cursor = cursor.max(e);
                continue;
            }
            let ms = e - s;
            totals.active_ms += ms;
            if r.ended.is_none() {
                totals.in_progress_ms += ms;
            }
            app.active_ms += ms;
            if let Some(p) = projects.get_mut(&r.project_id) {
                p.active_ms += ms;
            }
            session.0 += ms;
            spread(&mut days, s, e);
            cursor = e;
        }

        // Identifiable idle: after an activity that ended because of idle,
        // until the next activity of the same session (within the range).
        for (i, next_start) in idle_after {
            let r = &rows[i];
            if r.end_reason.as_deref() == Some("idle")
                && let Some(ended) = r.ended
            {
                let s = ended.max(start.0);
                let e = next_start.min(end.0);
                if e > s {
                    totals.idle_ms += e - s;
                }
            }
        }

        totals.session_count = i64::try_from(per_session.len()).unwrap_or(i64::MAX);
        totals.app_count =
            i64::try_from(apps.values().filter(|a| a.active_ms > 0).count()).unwrap_or(0);

        let mut session_bins: Vec<SessionBin> = (0..=SESSION_BIN_EDGES_MS.len())
            .map(|i| SessionBin {
                min_ms: if i == 0 {
                    0
                } else {
                    SESSION_BIN_EDGES_MS[i - 1]
                },
                max_ms: SESSION_BIN_EDGES_MS.get(i).copied(),
                sessions: 0,
                latest_session_id: None,
                latest_started_at: None,
            })
            .collect();
        for (&id, &(active, started)) in &per_session {
            let i = SESSION_BIN_EDGES_MS.partition_point(|&edge| edge <= active);
            let bin = &mut session_bins[i];
            bin.sessions += 1;
            if bin.latest_started_at.is_none_or(|t| t.0 < started) {
                bin.latest_started_at = Some(Timestamp(started));
                bin.latest_session_id = Some(id);
            }
        }

        let domains = self.domain_usage(start, end, now, &filter, &activity_end)?;

        let mut apps: Vec<AppUsage> = apps.into_values().collect();
        apps.sort_by(|a, b| {
            b.active_ms
                .cmp(&a.active_ms)
                .then_with(|| a.app_name.cmp(&b.app_name))
        });
        let mut projects: Vec<ProjectUsage> = projects.into_values().collect();
        projects.sort_by(|a, b| {
            b.active_ms
                .cmp(&a.active_ms)
                .then_with(|| a.project_name.cmp(&b.project_name))
        });

        Ok(AnalyticsReport {
            start,
            end,
            totals,
            days,
            apps,
            projects,
            domains,
            session_bins,
        })
    }

    /// Browser pages per domain in `[start, end)`. With an activity filter,
    /// only pages linked to the selected activities count.
    fn domain_usage(
        &self,
        start: Timestamp,
        end: Timestamp,
        now: Timestamp,
        filter: &ActivityFilter,
        activity_end: &HashMap<i64, i64>,
    ) -> CoreResult<Vec<DomainUsage>> {
        let filtered = filter.app_id.is_some()
            || filter.project_id.is_some()
            || filter.session_id.is_some()
            || filter.text.as_deref().is_some_and(|t| !t.trim().is_empty());
        let mut stmt = self
            .conn
            .prepare(
                "SELECT occurred_at, domain, activity_id FROM browser_events \
                 WHERE occurred_at >= ?1 AND occurred_at < ?2 AND domain <> '' \
                 ORDER BY occurred_at, id",
            )
            .map_err(db_err)?;
        let events: Vec<(i64, String, Option<i64>)> = stmt
            .query_map(
                params_from_iter([Value::Integer(start.0), Value::Integer(end.0)]),
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        let selected: HashSet<i64> = activity_end.keys().copied().collect();
        let events: Vec<_> = events
            .into_iter()
            .filter(|(_, _, a)| !filtered || a.is_some_and(|a| selected.contains(&a)))
            .collect();

        let mut by_domain: HashMap<String, DomainUsage> = HashMap::new();
        for (i, (at, domain, activity)) in events.iter().enumerate() {
            let entry = by_domain
                .entry(domain.clone())
                .or_insert_with(|| DomainUsage {
                    domain: domain.clone(),
                    visits: 0,
                    estimated_ms: 0,
                    last_visit_at: Timestamp(*at),
                });
            entry.visits += 1;
            entry.last_visit_at = Timestamp(entry.last_visit_at.0.max(*at));
            // Estimate: until the next page in the same browser activity, or
            // that activity's end. Pages not linked to an activity get none.
            if let Some(a) = activity
                && let Some(&a_end) = activity_end.get(a)
            {
                let next = events[i + 1..]
                    .iter()
                    .find(|(_, _, other)| other == &Some(*a))
                    .map_or(a_end, |(t, _, _)| *t);
                let until = next.min(a_end).min(end.0).min(now.0);
                if until > *at {
                    entry.estimated_ms += until - at;
                }
            }
        }
        let mut domains: Vec<DomainUsage> = by_domain.into_values().collect();
        domains.sort_by(|a, b| {
            b.visits
                .cmp(&a.visits)
                .then_with(|| a.domain.cmp(&b.domain))
        });
        Ok(domains)
    }
}

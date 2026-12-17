//! Knowledge Graph read model built strictly from stored SQLite records.
//!
//! Every node and edge originates from existing tables (`applications`,
//! `projects`, `sessions`, `activities`, `browser_events`, `file_events`,
//! `git_events`, `privacy_rules`). No relationships are guessed or synthesized
//! without a recorded database link, and no filesystem or network calls happen.

use std::collections::{HashMap, HashSet};

use dtm_core::error::CoreResult;
use dtm_core::records::{
    GraphCategoryCounts, GraphEdge, GraphEdgeKind, GraphMeta, GraphNode, GraphNodeKind,
    KnowledgeGraph,
};
use dtm_core::time::Timestamp;
use dtm_privacy::paths;
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params, params_from_iter};

use crate::{Database, db_err};

/// Parameters for building a bounded Knowledge Graph slice.
#[derive(Debug, Clone, Default)]
pub struct GraphFilter {
    pub start: Option<Timestamp>,
    pub end: Option<Timestamp>,
    pub categories: Vec<GraphNodeKind>,
    pub search: Option<String>,
    pub focus_node_id: Option<String>,
    pub include_connected: bool,
    pub limit_per_kind: u32,
}

fn like_escape(term: &str) -> String {
    let mut out = String::with_capacity(term.len() + 2);
    out.push('%');
    for c in term.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

fn search_pattern(search: Option<&str>) -> Option<String> {
    search
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| like_escape(&s.to_lowercase()))
}

fn range_clause_activity(
    start: Option<Timestamp>,
    end: Option<Timestamp>,
    alias: &str,
    values: &mut Vec<Value>,
) -> String {
    let mut clauses = Vec::new();
    if let Some(e) = end {
        values.push(Value::Integer(e.0));
        clauses.push(format!("{alias}.started_at < ?{}", values.len()));
    }
    if let Some(s) = start {
        values.push(Value::Integer(s.0));
        let idx = values.len();
        clauses.push(format!(
            "({alias}.ended_at IS NULL OR {alias}.ended_at > ?{idx} OR {alias}.started_at >= ?{idx})"
        ));
    }
    if clauses.is_empty() {
        "1 = 1".to_owned()
    } else {
        clauses.join(" AND ")
    }
}

fn range_clause_point(
    start: Option<Timestamp>,
    end: Option<Timestamp>,
    col: &str,
    values: &mut Vec<Value>,
) -> String {
    let mut clauses = Vec::new();
    if let Some(s) = start {
        values.push(Value::Integer(s.0));
        clauses.push(format!("{col} >= ?{}", values.len()));
    }
    if let Some(e) = end {
        values.push(Value::Integer(e.0));
        clauses.push(format!("{col} < ?{}", values.len()));
    }
    if clauses.is_empty() {
        "1 = 1".to_owned()
    } else {
        clauses.join(" AND ")
    }
}

/// Extract normalized path portion of a sanitized URL (`http(s)://host[:port]/path`).
fn url_path(url: &str) -> &str {
    let Some((_, rest)) = url.split_once("://") else {
        return "";
    };
    match rest.find('/') {
        Some(i) => &rest[i..],
        None => "/",
    }
}

/// Identify browser events whose recorded metadata reflects search activity.
/// Only uses stored domain, sanitized URL path, and page title.
pub(crate) fn is_search_browser_event(domain: &str, url: &str, title: &str) -> bool {
    let d = domain.to_ascii_lowercase();
    let path = url_path(url).to_ascii_lowercase();
    let t = title.to_ascii_lowercase();
    if path.starts_with("/search") || path.contains("/search/") {
        return true;
    }
    if t.ends_with(" - google search")
        || t.ends_with(" - bing")
        || t.ends_with(" at duckduckgo")
        || t.ends_with(" - brave search")
        || t.ends_with(" - ecosia")
        || t.ends_with(" - kagi search")
    {
        return true;
    }
    matches!(
        d.as_str(),
        "duckduckgo.com" | "search.brave.com" | "search.yahoo.com" | "kagi.com" | "perplexity.ai"
    ) && !title.trim().is_empty()
}

fn path_basename(raw: &str) -> String {
    let trimmed = raw.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .map_or_else(|| raw.to_owned(), str::to_owned)
}

fn parent_dir_display(raw: &str) -> Option<String> {
    let trimmed = raw.trim_end_matches(['/', '\\']);
    let idx = trimmed.rfind(['/', '\\'])?;
    if idx == 0 {
        return None;
    }
    let parent = &trimmed[..idx];
    // Preserve drive root like "C:/" instead of "C:".
    if parent.len() == 2 && parent.ends_with(':') {
        Some(format!("{parent}/"))
    } else {
        Some(parent.to_owned())
    }
}

fn app_node_id(app_key: &str) -> String {
    format!("app:{app_key}")
}

fn project_node_id(id: i64) -> String {
    format!("project:{id}")
}

fn website_node_id(domain: &str) -> String {
    format!("website:{}", domain.to_ascii_lowercase())
}

fn page_node_id(url: &str) -> String {
    format!("page:{url}")
}

fn search_node_id(url: &str, title: &str) -> String {
    format!("search:{url}|{title}")
}

fn file_node_id(path: &str) -> String {
    format!("file:{}", paths::normalize(path))
}

fn folder_node_id(path: &str) -> String {
    format!("folder:{}", paths::normalize(path))
}

fn session_node_id(id: i64) -> String {
    format!("session:{id}")
}

fn activity_node_id(id: i64) -> String {
    format!("activity:{id}")
}

fn edge_id(source: &str, kind: GraphEdgeKind, target: &str) -> String {
    let k = match kind {
        GraphEdgeKind::UsedInSession => "used_in_session",
        GraphEdgeKind::RecordedActivity => "recorded_activity",
        GraphEdgeKind::WorkedOnProject => "worked_on_project",
        GraphEdgeKind::VisitedWebsite => "visited_website",
        GraphEdgeKind::VisitedPage => "visited_page",
        GraphEdgeKind::SearchedOn => "searched_on",
        GraphEdgeKind::ContainsFolder => "contains_folder",
        GraphEdgeKind::ContainsFile => "contains_file",
        GraphEdgeKind::ModifiedInSession => "modified_in_session",
    };
    format!("{source}->{k}->{target}")
}

fn browser_app_keys(browser: &str) -> &'static [&'static str] {
    match browser.to_ascii_lowercase().as_str() {
        "chrome" => &["chrome.exe", "google-chrome", "chromium.exe"],
        "edge" | "msedge" => &["msedge.exe"],
        "firefox" => &["firefox.exe"],
        "brave" => &["brave.exe"],
        _ => &[],
    }
}

struct GraphBuilder {
    nodes: HashMap<String, GraphNode>,
    edges: HashMap<String, GraphEdge>,
    truncated: bool,
}

impl GraphBuilder {
    fn new() -> Self {
        Self {
            nodes: HashMap::new(),
            edges: HashMap::new(),
            truncated: false,
        }
    }

    fn insert_node(&mut self, node: GraphNode) {
        self.nodes.entry(node.id.clone()).or_insert(node);
    }

    fn insert_edge(
        &mut self,
        source: String,
        target: String,
        kind: GraphEdgeKind,
        label: &str,
        weight: i64,
    ) {
        if source == target {
            return;
        }
        let id = edge_id(&source, kind, &target);
        self.edges
            .entry(id.clone())
            .and_modify(|e| {
                e.weight += weight;
            })
            .or_insert(GraphEdge {
                id,
                source,
                target,
                kind,
                label: label.to_owned(),
                weight,
            });
    }

    fn into_graph(mut self, counts: GraphCategoryCounts) -> KnowledgeGraph {
        let keys: HashSet<String> = self.nodes.keys().cloned().collect();
        self.edges
            .retain(|_, e| keys.contains(&e.source) && keys.contains(&e.target));
        let mut nodes: Vec<GraphNode> = self.nodes.into_values().collect();
        nodes.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.id.cmp(&b.id)));
        let mut edges: Vec<GraphEdge> = self.edges.into_values().collect();
        edges.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.id.cmp(&b.id)));
        KnowledgeGraph {
            nodes,
            edges,
            counts,
            truncated: self.truncated,
        }
    }
}

#[derive(Debug)]
struct BrowserAggRow {
    url: String,
    domain: String,
    title: String,
    browser: String,
    visits: i64,
    last_at: i64,
    session_id: Option<i64>,
    activity_id: Option<i64>,
}

#[derive(Debug)]
struct FileAggRow {
    path: String,
    last_change: String,
    events: i64,
    last_at: i64,
    project_id: Option<i64>,
    project_name: Option<String>,
    session_id: Option<i64>,
}

struct ProjectRow {
    id: i64,
    name: String,
    root_path: String,
    git_path: Option<String>,
    created_at: i64,
    act_count: i64,
    active_ms: i64,
    file_count: i64,
    commit_count: i64,
    branch: Option<String>,
    last_at: Option<i64>,
}

fn push_project_node(builder: &mut GraphBuilder, row: ProjectRow) {
    let mut metadata = vec![
        GraphMeta {
            key: "Root folder".into(),
            value: row.root_path.clone(),
        },
        GraphMeta {
            key: "Activities".into(),
            value: row.act_count.to_string(),
        },
        GraphMeta {
            key: "File events".into(),
            value: row.file_count.to_string(),
        },
    ];
    if row.git_path.is_some() {
        metadata.push(GraphMeta {
            key: "Git commits".into(),
            value: row.commit_count.to_string(),
        });
    }
    if let Some(b) = row.branch.as_ref() {
        metadata.push(GraphMeta {
            key: "Git branch".into(),
            value: b.clone(),
        });
    }

    builder.insert_node(GraphNode {
        id: project_node_id(row.id),
        kind: GraphNodeKind::Project,
        label: row.name,
        subtitle: row.branch.or(Some(row.root_path)),
        app_id: None,
        timestamp: Some(Timestamp(row.last_at.unwrap_or(row.created_at))),
        activity_id: None,
        session_id: None,
        project_id: Some(row.id),
        count: (row.act_count + row.file_count).max(1),
        active_ms: row.active_ms,
        expandable: true,
        metadata,
    });
}

struct OneAppRow {
    display_name: String,
    exe_path: Option<String>,
    first_seen: i64,
    act_count: i64,
    total_ms: i64,
    last_at: Option<i64>,
}

struct OneFileRow {
    change: String,
    events: i64,
    last_at: i64,
    project_id: Option<i64>,
    session_id: Option<i64>,
}

struct ActivityLinkRef {
    id: String,
    app_id: Option<String>,
    session_id: Option<i64>,
    project_id: Option<i64>,
}

fn load_one_folder(builder: &mut GraphBuilder, folder_path: &str) {
    let id = folder_node_id(folder_path);
    if builder.nodes.contains_key(&id) {
        return;
    }
    builder.insert_node(GraphNode {
        id,
        kind: GraphNodeKind::Folder,
        label: path_basename(folder_path),
        subtitle: Some(folder_path.to_owned()),
        app_id: None,
        timestamp: None,
        activity_id: None,
        session_id: None,
        project_id: None,
        count: 1,
        active_ms: 0,
        expandable: true,
        metadata: vec![GraphMeta {
            key: "Folder".into(),
            value: folder_path.to_owned(),
        }],
    });
}

fn push_browser_node(builder: &mut GraphBuilder, row: BrowserAggRow, is_search: bool) {
    let id = if is_search {
        search_node_id(&row.url, &row.title)
    } else {
        page_node_id(&row.url)
    };
    if builder.nodes.contains_key(&id) {
        return;
    }
    let fallback = if is_search { &row.domain } else { &row.url };
    let label = if row.title.trim().is_empty() {
        fallback.clone()
    } else {
        row.title.clone()
    };
    builder.insert_node(GraphNode {
        id,
        kind: if is_search {
            GraphNodeKind::Search
        } else {
            GraphNodeKind::Page
        },
        label,
        subtitle: Some(row.domain.clone()),
        app_id: None,
        timestamp: Some(Timestamp(row.last_at)),
        activity_id: row.activity_id,
        session_id: row.session_id,
        project_id: None,
        count: row.visits,
        active_ms: 0,
        expandable: true,
        metadata: vec![
            GraphMeta {
                key: "Domain".into(),
                value: row.domain,
            },
            GraphMeta {
                key: "Sanitized URL".into(),
                value: row.url,
            },
            GraphMeta {
                key: "Browser".into(),
                value: row.browser,
            },
            GraphMeta {
                key: "Visits".into(),
                value: row.visits.to_string(),
            },
        ],
    });
}

impl Database {
    /// Build a bounded Knowledge Graph slice from stored SQLite records.
    pub fn knowledge_graph(
        &self,
        filter: &GraphFilter,
        now: Timestamp,
    ) -> CoreResult<KnowledgeGraph> {
        let limit = filter.limit_per_kind.clamp(1, 200);
        let counts = self.graph_counts(filter.start, filter.end)?;
        let mut builder = GraphBuilder::new();

        if let Some(focus) = filter.focus_node_id.as_deref() {
            self.expand_focus_node(&mut builder, focus, filter, limit, now)?;
        } else {
            self.load_overview(&mut builder, filter, limit, now)?;
        }

        self.connect_present_nodes(&mut builder, filter)?;
        Ok(builder.into_graph(counts))
    }

    fn graph_counts(
        &self,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) -> CoreResult<GraphCategoryCounts> {
        let has_range = start.is_some() || end.is_some();
        let applications = if has_range {
            let mut vals = Vec::new();
            let rc = range_clause_activity(start, end, "a", &mut vals);
            let sql = format!("SELECT COUNT(DISTINCT application_id) FROM activities a WHERE {rc}");
            self.conn
                .query_row(&sql, params_from_iter(vals), |r| r.get(0))
                .map_err(db_err)?
        } else {
            self.conn
                .query_row("SELECT COUNT(*) FROM applications", [], |r| r.get(0))
                .map_err(db_err)?
        };

        let projects = if has_range {
            let mut vals = Vec::new();
            let rc_a = range_clause_activity(start, end, "a", &mut vals);
            let rc_f = range_clause_point(start, end, "f.occurred_at", &mut vals);
            let sql = format!(
                "SELECT COUNT(*) FROM projects p WHERE EXISTS \
                 (SELECT 1 FROM activities a WHERE a.project_id = p.id AND {rc_a}) \
                 OR EXISTS (SELECT 1 FROM file_events f WHERE f.project_id = p.id AND {rc_f})"
            );
            self.conn
                .query_row(&sql, params_from_iter(vals), |r| r.get(0))
                .map_err(db_err)?
        } else {
            self.conn
                .query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))
                .map_err(db_err)?
        };

        let mut b_vals = Vec::new();
        let rc_b = range_clause_point(start, end, "occurred_at", &mut b_vals);
        let websites: i64 = self
            .conn
            .query_row(
                &format!("SELECT COUNT(DISTINCT domain) FROM browser_events WHERE {rc_b}"),
                params_from_iter(b_vals.clone()),
                |r| r.get(0),
            )
            .map_err(db_err)?;

        let (pages, searches) = self.count_pages_and_searches(start, end)?;

        let mut f_vals = Vec::new();
        let rc_f = range_clause_point(start, end, "occurred_at", &mut f_vals);
        let files: i64 = self
            .conn
            .query_row(
                &format!("SELECT COUNT(DISTINCT path) FROM file_events WHERE {rc_f}"),
                params_from_iter(f_vals),
                |r| r.get(0),
            )
            .map_err(db_err)?;

        let folders = self.count_folders(start, end)?;

        let mut s_vals = Vec::new();
        let rc_s = range_clause_activity(start, end, "s", &mut s_vals);
        let sessions: i64 = self
            .conn
            .query_row(
                &format!("SELECT COUNT(*) FROM sessions s WHERE {rc_s}"),
                params_from_iter(s_vals),
                |r| r.get(0),
            )
            .map_err(db_err)?;

        let mut a_vals = Vec::new();
        let rc_a = range_clause_activity(start, end, "a", &mut a_vals);
        let activities: i64 = self
            .conn
            .query_row(
                &format!("SELECT COUNT(*) FROM activities a WHERE {rc_a}"),
                params_from_iter(a_vals),
                |r| r.get(0),
            )
            .map_err(db_err)?;

        Ok(GraphCategoryCounts {
            applications,
            projects,
            websites,
            pages,
            searches,
            files,
            folders,
            sessions,
            activities,
        })
    }

    fn count_pages_and_searches(
        &self,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) -> CoreResult<(i64, i64)> {
        let mut vals = Vec::new();
        let rc = range_clause_point(start, end, "occurred_at", &mut vals);
        let sql = format!("SELECT DISTINCT domain, url, title FROM browser_events WHERE {rc}");
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let mut rows = stmt.query(params_from_iter(vals)).map_err(db_err)?;
        let mut page_urls: HashSet<String> = HashSet::new();
        let mut search_keys: HashSet<String> = HashSet::new();
        while let Some(r) = rows.next().map_err(db_err)? {
            let domain: String = r.get(0).map_err(db_err)?;
            let url: String = r.get(1).map_err(db_err)?;
            let title: String = r.get(2).map_err(db_err)?;
            if is_search_browser_event(&domain, &url, &title) {
                search_keys.insert(search_node_id(&url, &title));
            } else {
                page_urls.insert(url);
            }
        }
        Ok((
            i64::try_from(page_urls.len()).unwrap_or(i64::MAX),
            i64::try_from(search_keys.len()).unwrap_or(i64::MAX),
        ))
    }

    fn count_folders(&self, start: Option<Timestamp>, end: Option<Timestamp>) -> CoreResult<i64> {
        let mut seen: HashSet<String> = HashSet::new();
        if start.is_none() && end.is_none() {
            let mut w_stmt = self
                .conn
                .prepare("SELECT value FROM privacy_rules WHERE kind = 'watch_folder'")
                .map_err(db_err)?;
            let mut w_rows = w_stmt.query([]).map_err(db_err)?;
            while let Some(r) = w_rows.next().map_err(db_err)? {
                let val: String = r.get(0).map_err(db_err)?;
                seen.insert(paths::normalize(&val));
            }
        }
        let mut f_vals = Vec::new();
        let rc = range_clause_point(start, end, "occurred_at", &mut f_vals);
        let mut f_stmt = self
            .conn
            .prepare(&format!("SELECT DISTINCT path FROM file_events WHERE {rc}"))
            .map_err(db_err)?;
        let mut f_rows = f_stmt.query(params_from_iter(f_vals)).map_err(db_err)?;
        while let Some(r) = f_rows.next().map_err(db_err)? {
            let path: String = r.get(0).map_err(db_err)?;
            if let Some(parent) = parent_dir_display(&path) {
                seen.insert(paths::normalize(&parent));
            }
        }
        Ok(i64::try_from(seen.len()).unwrap_or(i64::MAX))
    }

    fn load_overview(
        &self,
        builder: &mut GraphBuilder,
        filter: &GraphFilter,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        let kinds: HashSet<GraphNodeKind> = if filter.categories.is_empty() {
            [
                GraphNodeKind::Application,
                GraphNodeKind::Project,
                GraphNodeKind::Website,
                GraphNodeKind::Page,
                GraphNodeKind::Search,
                GraphNodeKind::File,
                GraphNodeKind::Folder,
                GraphNodeKind::Session,
                GraphNodeKind::Activity,
            ]
            .into_iter()
            .collect()
        } else {
            filter.categories.iter().copied().collect()
        };

        let pat = search_pattern(filter.search.as_deref());

        if kinds.contains(&GraphNodeKind::Application) {
            self.load_applications(
                builder,
                filter.start,
                filter.end,
                pat.as_deref(),
                limit,
                now,
            )?;
        }
        if kinds.contains(&GraphNodeKind::Project) {
            self.load_projects(
                builder,
                filter.start,
                filter.end,
                pat.as_deref(),
                limit,
                now,
            )?;
        }
        if kinds.contains(&GraphNodeKind::Website) {
            self.load_websites(builder, filter.start, filter.end, pat.as_deref(), limit)?;
        }
        if kinds.contains(&GraphNodeKind::Page) || kinds.contains(&GraphNodeKind::Search) {
            self.load_pages_and_searches(
                builder,
                filter,
                kinds.contains(&GraphNodeKind::Page),
                kinds.contains(&GraphNodeKind::Search),
                limit,
            )?;
        }
        if kinds.contains(&GraphNodeKind::Folder) {
            self.load_folders(builder, filter.start, filter.end, pat.as_deref(), limit)?;
        }
        if kinds.contains(&GraphNodeKind::File) {
            self.load_files(builder, filter.start, filter.end, pat.as_deref(), limit)?;
        }
        if kinds.contains(&GraphNodeKind::Session) {
            self.load_sessions(
                builder,
                filter.start,
                filter.end,
                pat.as_deref(),
                limit,
                now,
            )?;
        }
        if kinds.contains(&GraphNodeKind::Activity) {
            self.load_activities(
                builder,
                filter.start,
                filter.end,
                pat.as_deref(),
                limit,
                now,
            )?;
        }

        // If user filtered to a subset of categories (or searched) and asked for connected context,
        // pull 1-hop neighbors for the primary nodes that matched (without inventing nodes when primary is empty).
        if !builder.nodes.is_empty()
            && ((filter.include_connected && !filter.categories.is_empty()) || pat.is_some())
        {
            let seeds: Vec<String> = builder.nodes.keys().take(18).cloned().collect();
            let neighbor_limit = (limit / 2).clamp(4, 15);
            for seed in seeds {
                self.expand_focus_node(builder, &seed, filter, neighbor_limit, now)?;
            }
        }
        Ok(())
    }

    fn load_applications(
        &self,
        builder: &mut GraphBuilder,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        pat: Option<&str>,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let has_range = start.is_some() || end.is_some();
        let rc = range_clause_activity(start, end, "a", &mut vals);
        let search_sql = if let Some(p) = pat {
            vals.push(Value::Text(p.to_owned()));
            let idx = vals.len();
            format!(
                "AND (LOWER(ap.display_name) LIKE ?{idx} ESCAPE '\\' OR LOWER(ap.app_key) LIKE ?{idx} ESCAPE '\\')"
            )
        } else {
            String::new()
        };
        let having = if has_range {
            "HAVING COUNT(a.id) > 0"
        } else {
            ""
        };
        vals.push(Value::Integer(now.0));
        let now_idx = vals.len();
        vals.push(Value::Integer(i64::from(limit) + 1));
        let lim_idx = vals.len();

        let sql = format!(
            "SELECT ap.app_key, ap.display_name, ap.exe_path, ap.first_seen_at, \
                    COUNT(a.id) AS act_count, \
                    COALESCE(SUM(MAX(0, COALESCE(a.ended_at, ?{now_idx}) - a.started_at)), 0) AS total_ms, \
                    MAX(a.started_at) AS last_at \
             FROM applications ap \
             LEFT JOIN activities a ON a.application_id = ap.id AND ({rc}) \
             WHERE 1 = 1 {search_sql} \
             GROUP BY ap.id {having} \
             ORDER BY act_count DESC, total_ms DESC, ap.display_name COLLATE NOCASE \
             LIMIT ?{lim_idx}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let mut rows = stmt.query(params_from_iter(vals)).map_err(db_err)?;
        let mut count = 0_u32;
        while let Some(r) = rows.next().map_err(db_err)? {
            count += 1;
            if count > limit {
                builder.truncated = true;
                break;
            }
            let app_key: String = r.get(0).map_err(db_err)?;
            let display_name: String = r.get(1).map_err(db_err)?;
            let exe_path: Option<String> = r.get(2).map_err(db_err)?;
            let first_seen: i64 = r.get(3).map_err(db_err)?;
            let act_count: i64 = r.get(4).map_err(db_err)?;
            let total_ms: i64 = r.get(5).map_err(db_err)?;
            let last_at: Option<i64> = r.get(6).map_err(db_err)?;

            let mut metadata = vec![
                GraphMeta {
                    key: "Executable".into(),
                    value: app_key.clone(),
                },
                GraphMeta {
                    key: "Activities".into(),
                    value: act_count.to_string(),
                },
            ];
            if let Some(path) = exe_path.as_ref() {
                metadata.push(GraphMeta {
                    key: "Path".into(),
                    value: path.clone(),
                });
            }

            builder.insert_node(GraphNode {
                id: app_node_id(&app_key),
                kind: GraphNodeKind::Application,
                label: display_name,
                subtitle: Some(app_key.clone()),
                app_id: Some(app_key),
                timestamp: Some(Timestamp(last_at.unwrap_or(first_seen))),
                activity_id: None,
                session_id: None,
                project_id: None,
                count: act_count.max(1),
                active_ms: total_ms,
                expandable: true,
                metadata,
            });
        }
        Ok(())
    }

    fn load_projects(
        &self,
        builder: &mut GraphBuilder,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        pat: Option<&str>,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let has_range = start.is_some() || end.is_some();
        let rc_a = range_clause_activity(start, end, "a", &mut vals);
        let rc_f = range_clause_point(start, end, "f.occurred_at", &mut vals);
        let search_sql = if let Some(p) = pat {
            vals.push(Value::Text(p.to_owned()));
            let idx = vals.len();
            format!(
                "AND (LOWER(p.name) LIKE ?{idx} ESCAPE '\\' OR LOWER(p.root_path) LIKE ?{idx} ESCAPE '\\')"
            )
        } else {
            String::new()
        };
        let range_exists = if has_range {
            format!(
                "AND (EXISTS (SELECT 1 FROM activities a WHERE a.project_id = p.id AND {rc_a}) \
                 OR EXISTS (SELECT 1 FROM file_events f WHERE f.project_id = p.id AND {rc_f}))"
            )
        } else {
            String::new()
        };
        vals.push(Value::Integer(now.0));
        let now_idx = vals.len();
        vals.push(Value::Integer(i64::from(limit) + 1));
        let lim_idx = vals.len();

        let sql = format!(
            "SELECT p.id, p.name, p.root_path, p.git_path, p.created_at, \
                    (SELECT COUNT(*) FROM activities a WHERE a.project_id = p.id AND ({rc_a})), \
                    (SELECT COALESCE(SUM(MAX(0, COALESCE(a.ended_at, ?{now_idx}) - a.started_at)), 0) \
                       FROM activities a WHERE a.project_id = p.id AND ({rc_a})), \
                    (SELECT COUNT(*) FROM file_events f WHERE f.project_id = p.id AND ({rc_f})), \
                    (SELECT COUNT(*) FROM git_events g WHERE g.project_id = p.id AND g.kind = 'commit'), \
                    (SELECT g.branch FROM git_events g WHERE g.project_id = p.id AND g.branch IS NOT NULL \
                       ORDER BY g.observed_at DESC, g.id DESC LIMIT 1), \
                    (SELECT MAX(a.started_at) FROM activities a WHERE a.project_id = p.id AND ({rc_a})) \
             FROM projects p \
             WHERE 1 = 1 {search_sql} {range_exists} \
             ORDER BY 6 DESC, 8 DESC, p.name COLLATE NOCASE \
             LIMIT ?{lim_idx}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(params_from_iter(vals), |r| {
                Ok(ProjectRow {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    root_path: r.get(2)?,
                    git_path: r.get(3)?,
                    created_at: r.get(4)?,
                    act_count: r.get(5)?,
                    active_ms: r.get(6)?,
                    file_count: r.get(7)?,
                    commit_count: r.get(8)?,
                    branch: r.get(9)?,
                    last_at: r.get(10)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        let mut count = 0_u32;
        for row in rows {
            count += 1;
            if count > limit {
                builder.truncated = true;
                break;
            }
            push_project_node(builder, row);
        }
        Ok(())
    }

    fn load_websites(
        &self,
        builder: &mut GraphBuilder,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        pat: Option<&str>,
        limit: u32,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let rc = range_clause_point(start, end, "b.occurred_at", &mut vals);
        let search_sql = if let Some(p) = pat {
            vals.push(Value::Text(p.to_owned()));
            let idx = vals.len();
            format!(
                "AND (LOWER(b.domain) LIKE ?{idx} ESCAPE '\\' OR LOWER(b.title) LIKE ?{idx} ESCAPE '\\')"
            )
        } else {
            String::new()
        };
        vals.push(Value::Integer(i64::from(limit) + 1));
        let lim_idx = vals.len();
        let sql = format!(
            "SELECT b.domain, COUNT(*) AS visits, COUNT(DISTINCT b.url) AS pages, \
                    MAX(b.occurred_at) AS last_at, MAX(b.session_id), MAX(b.activity_id) \
             FROM browser_events b \
             WHERE ({rc}) AND b.domain <> '' {search_sql} \
             GROUP BY b.domain \
             ORDER BY visits DESC, last_at DESC \
             LIMIT ?{lim_idx}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let mut rows = stmt.query(params_from_iter(vals)).map_err(db_err)?;
        let mut count = 0_u32;
        while let Some(r) = rows.next().map_err(db_err)? {
            count += 1;
            if count > limit {
                builder.truncated = true;
                break;
            }
            let domain: String = r.get(0).map_err(db_err)?;
            let visits: i64 = r.get(1).map_err(db_err)?;
            let unique_pages: i64 = r.get(2).map_err(db_err)?;
            let last_at: i64 = r.get(3).map_err(db_err)?;
            let session_id: Option<i64> = r.get(4).map_err(db_err)?;
            let activity_id: Option<i64> = r.get(5).map_err(db_err)?;

            builder.insert_node(GraphNode {
                id: website_node_id(&domain),
                kind: GraphNodeKind::Website,
                label: domain.clone(),
                subtitle: Some(format!("{unique_pages} pages · {visits} visits")),
                app_id: None,
                timestamp: Some(Timestamp(last_at)),
                activity_id,
                session_id,
                project_id: None,
                count: visits,
                active_ms: 0,
                expandable: true,
                metadata: vec![
                    GraphMeta {
                        key: "Domain".into(),
                        value: domain,
                    },
                    GraphMeta {
                        key: "Visits".into(),
                        value: visits.to_string(),
                    },
                    GraphMeta {
                        key: "Unique pages".into(),
                        value: unique_pages.to_string(),
                    },
                ],
            });
        }
        Ok(())
    }

    fn load_pages_and_searches(
        &self,
        builder: &mut GraphBuilder,
        filter: &GraphFilter,
        want_pages: bool,
        want_searches: bool,
        limit: u32,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let rc = range_clause_point(filter.start, filter.end, "b.occurred_at", &mut vals);
        let pat = search_pattern(filter.search.as_deref());
        let search_sql = if let Some(p) = pat {
            vals.push(Value::Text(p));
            let idx = vals.len();
            format!(
                "AND (LOWER(b.domain) LIKE ?{idx} ESCAPE '\\' \
                 OR LOWER(b.title) LIKE ?{idx} ESCAPE '\\' \
                 OR LOWER(b.url) LIKE ?{idx} ESCAPE '\\')"
            )
        } else {
            String::new()
        };
        let fetch_limit = i64::from(limit) * 3 + 10;
        vals.push(Value::Integer(fetch_limit));
        let lim_idx = vals.len();
        let sql = format!(
            "SELECT b.url, b.domain, b.title, b.browser, COUNT(*) AS visits, \
                    MAX(b.occurred_at) AS last_at, MAX(b.session_id), MAX(b.activity_id) \
             FROM browser_events b \
             WHERE ({rc}) {search_sql} \
             GROUP BY b.url, b.title \
             ORDER BY last_at DESC \
             LIMIT ?{lim_idx}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(params_from_iter(vals), |r| {
                Ok(BrowserAggRow {
                    url: r.get(0)?,
                    domain: r.get(1)?,
                    title: r.get(2)?,
                    browser: r.get(3)?,
                    visits: r.get(4)?,
                    last_at: r.get(5)?,
                    session_id: r.get(6)?,
                    activity_id: r.get(7)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;

        let mut page_count = 0_u32;
        let mut search_count = 0_u32;
        for row in rows {
            let is_search = is_search_browser_event(&row.domain, &row.url, &row.title);
            if is_search {
                if !want_searches {
                    continue;
                }
                search_count += 1;
                if search_count > limit {
                    builder.truncated = true;
                    continue;
                }
                push_browser_node(builder, row, true);
            } else {
                if !want_pages || builder.nodes.contains_key(&page_node_id(&row.url)) {
                    continue;
                }
                page_count += 1;
                if page_count > limit {
                    builder.truncated = true;
                    continue;
                }
                push_browser_node(builder, row, false);
            }
        }
        Ok(())
    }

    fn load_folders(
        &self,
        builder: &mut GraphBuilder,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        pat: Option<&str>,
        limit: u32,
    ) -> CoreResult<()> {
        let mut loaded = if start.is_none() && end.is_none() {
            self.load_watch_folders(builder, pat, limit)?
        } else {
            0
        };
        self.load_file_parent_folders(builder, start, end, pat, limit, &mut loaded)
    }

    fn load_watch_folders(
        &self,
        builder: &mut GraphBuilder,
        pat: Option<&str>,
        limit: u32,
    ) -> CoreResult<u32> {
        let mut loaded = 0_u32;
        let mut w_vals = Vec::new();
        let search_w = if let Some(p) = pat {
            w_vals.push(Value::Text(p.to_owned()));
            format!("AND LOWER(value) LIKE ?{} ESCAPE '\\'", w_vals.len())
        } else {
            String::new()
        };
        let mut w_stmt = self
            .conn
            .prepare(&format!(
                "SELECT value, enabled, created_at FROM privacy_rules \
                 WHERE kind = 'watch_folder' {search_w} ORDER BY value COLLATE NOCASE"
            ))
            .map_err(db_err)?;
        let mut w_rows = w_stmt.query(params_from_iter(w_vals)).map_err(db_err)?;
        while let Some(r) = w_rows.next().map_err(db_err)? {
            if loaded >= limit {
                builder.truncated = true;
                break;
            }
            let val: String = r.get(0).map_err(db_err)?;
            let enabled: i64 = r.get(1).map_err(db_err)?;
            let created_at: i64 = r.get(2).map_err(db_err)?;
            builder.insert_node(GraphNode {
                id: folder_node_id(&val),
                kind: GraphNodeKind::Folder,
                label: path_basename(&val),
                subtitle: Some(val.clone()),
                app_id: None,
                timestamp: Some(Timestamp(created_at)),
                activity_id: None,
                session_id: None,
                project_id: None,
                count: 1,
                active_ms: 0,
                expandable: true,
                metadata: vec![
                    GraphMeta {
                        key: "Folder".into(),
                        value: val,
                    },
                    GraphMeta {
                        key: "Status".into(),
                        value: if enabled == 1 {
                            "Approved (active)".into()
                        } else {
                            "Approved (paused)".into()
                        },
                    },
                ],
            });
            loaded += 1;
        }
        Ok(loaded)
    }

    fn load_file_parent_folders(
        &self,
        builder: &mut GraphBuilder,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        pat: Option<&str>,
        limit: u32,
        loaded: &mut u32,
    ) -> CoreResult<()> {
        let mut f_vals = Vec::new();
        let rc = range_clause_point(start, end, "f.occurred_at", &mut f_vals);
        let search_f = if let Some(p) = pat {
            f_vals.push(Value::Text(p.to_owned()));
            format!("AND LOWER(f.path) LIKE ?{} ESCAPE '\\'", f_vals.len())
        } else {
            String::new()
        };
        let sql = format!(
            "SELECT f.path, COUNT(*) AS cnt, MAX(f.occurred_at) AS last_at, MAX(f.project_id) \
             FROM file_events f WHERE ({rc}) {search_f} GROUP BY f.path ORDER BY last_at DESC LIMIT 500"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let mut rows = stmt.query(params_from_iter(f_vals)).map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let path: String = r.get(0).map_err(db_err)?;
            let cnt: i64 = r.get(1).map_err(db_err)?;
            let last_at: i64 = r.get(2).map_err(db_err)?;
            let project_id: Option<i64> = r.get(3).map_err(db_err)?;
            let Some(parent) = parent_dir_display(&path) else {
                continue;
            };
            let fid = folder_node_id(&parent);
            if let Some(existing) = builder.nodes.get_mut(&fid) {
                existing.count += cnt;
                continue;
            }
            if *loaded >= limit {
                builder.truncated = true;
                break;
            }
            builder.insert_node(GraphNode {
                id: fid,
                kind: GraphNodeKind::Folder,
                label: path_basename(&parent),
                subtitle: Some(parent.clone()),
                app_id: None,
                timestamp: Some(Timestamp(last_at)),
                activity_id: None,
                session_id: None,
                project_id,
                count: cnt,
                active_ms: 0,
                expandable: true,
                metadata: vec![
                    GraphMeta {
                        key: "Folder".into(),
                        value: parent,
                    },
                    GraphMeta {
                        key: "Recorded events".into(),
                        value: cnt.to_string(),
                    },
                ],
            });
            *loaded += 1;
        }
        Ok(())
    }

    fn load_files(
        &self,
        builder: &mut GraphBuilder,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        pat: Option<&str>,
        limit: u32,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let rc = range_clause_point(start, end, "f.occurred_at", &mut vals);
        let search_sql = if let Some(p) = pat {
            vals.push(Value::Text(p.to_owned()));
            format!("AND LOWER(f.path) LIKE ?{} ESCAPE '\\'", vals.len())
        } else {
            String::new()
        };
        vals.push(Value::Integer(i64::from(limit) + 1));
        let lim_idx = vals.len();
        let sql = format!(
            "SELECT f.path, \
                    (SELECT f2.change FROM file_events f2 WHERE f2.path = f.path \
                       ORDER BY f2.occurred_at DESC, f2.id DESC LIMIT 1) AS last_change, \
                    COUNT(*) AS cnt, MAX(f.occurred_at) AS last_at, \
                    MAX(f.project_id), MAX(p.name), MAX(f.session_id) \
             FROM file_events f \
             LEFT JOIN projects p ON p.id = f.project_id \
             WHERE ({rc}) {search_sql} \
             GROUP BY f.path \
             ORDER BY last_at DESC \
             LIMIT ?{lim_idx}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(params_from_iter(vals), |r| {
                Ok(FileAggRow {
                    path: r.get(0)?,
                    last_change: r.get(1)?,
                    events: r.get(2)?,
                    last_at: r.get(3)?,
                    project_id: r.get(4)?,
                    project_name: r.get(5)?,
                    session_id: r.get(6)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;

        let mut count = 0_u32;
        for row in rows {
            count += 1;
            if count > limit {
                builder.truncated = true;
                break;
            }
            let mut metadata = vec![
                GraphMeta {
                    key: "Path".into(),
                    value: row.path.clone(),
                },
                GraphMeta {
                    key: "Last change".into(),
                    value: row.last_change.clone(),
                },
                GraphMeta {
                    key: "File events".into(),
                    value: row.events.to_string(),
                },
            ];
            if let Some(pname) = row.project_name.as_ref() {
                metadata.push(GraphMeta {
                    key: "Project".into(),
                    value: pname.clone(),
                });
            }
            builder.insert_node(GraphNode {
                id: file_node_id(&row.path),
                kind: GraphNodeKind::File,
                label: path_basename(&row.path),
                subtitle: Some(row.last_change),
                app_id: None,
                timestamp: Some(Timestamp(row.last_at)),
                activity_id: None,
                session_id: row.session_id,
                project_id: row.project_id,
                count: row.events,
                active_ms: 0,
                expandable: true,
                metadata,
            });
        }
        Ok(())
    }

    fn load_sessions(
        &self,
        builder: &mut GraphBuilder,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        pat: Option<&str>,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let rc = range_clause_activity(start, end, "s", &mut vals);
        let search_sql = if let Some(p) = pat {
            vals.push(Value::Text(p.to_owned()));
            let idx = vals.len();
            format!(
                "AND (CAST(s.id AS TEXT) LIKE ?{idx} ESCAPE '\\' \
                 OR EXISTS (SELECT 1 FROM activities a JOIN applications ap ON ap.id = a.application_id \
                            WHERE a.session_id = s.id AND (LOWER(a.title) LIKE ?{idx} ESCAPE '\\' OR LOWER(ap.display_name) LIKE ?{idx} ESCAPE '\\')))"
            )
        } else {
            String::new()
        };
        vals.push(Value::Integer(now.0));
        let now_idx = vals.len();
        vals.push(Value::Integer(i64::from(limit) + 1));
        let lim_idx = vals.len();

        let sql = format!(
            "SELECT s.id, s.started_at, s.ended_at, s.end_reason, \
                    (SELECT COUNT(*) FROM activities a WHERE a.session_id = s.id), \
                    (SELECT COALESCE(SUM(MAX(0, COALESCE(a.ended_at, ?{now_idx}) - a.started_at)), 0) \
                       FROM activities a WHERE a.session_id = s.id) \
             FROM sessions s \
             WHERE ({rc}) {search_sql} \
             ORDER BY s.started_at DESC, s.id DESC \
             LIMIT ?{lim_idx}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let mut rows = stmt.query(params_from_iter(vals)).map_err(db_err)?;
        let mut count = 0_u32;
        while let Some(r) = rows.next().map_err(db_err)? {
            count += 1;
            if count > limit {
                builder.truncated = true;
                break;
            }
            let sid: i64 = r.get(0).map_err(db_err)?;
            let started_at: i64 = r.get(1).map_err(db_err)?;
            let _ended_at: Option<i64> = r.get(2).map_err(db_err)?;
            let end_reason: Option<String> = r.get(3).map_err(db_err)?;
            let act_count: i64 = r.get(4).map_err(db_err)?;
            let active_ms: i64 = r.get(5).map_err(db_err)?;

            let mut metadata = vec![
                GraphMeta {
                    key: "Session".into(),
                    value: format!("#{sid}"),
                },
                GraphMeta {
                    key: "Activities".into(),
                    value: act_count.to_string(),
                },
            ];
            if let Some(reason) = end_reason.as_ref() {
                metadata.push(GraphMeta {
                    key: "End reason".into(),
                    value: reason.clone(),
                });
            }

            builder.insert_node(GraphNode {
                id: session_node_id(sid),
                kind: GraphNodeKind::Session,
                label: format!("Session #{sid}"),
                subtitle: end_reason.or_else(|| Some("In progress".into())),
                app_id: None,
                timestamp: Some(Timestamp(started_at)),
                activity_id: None,
                session_id: Some(sid),
                project_id: None,
                count: act_count.max(1),
                active_ms,
                expandable: true,
                metadata,
            });
        }
        Ok(())
    }

    fn load_activities(
        &self,
        builder: &mut GraphBuilder,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        pat: Option<&str>,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let rc = range_clause_activity(start, end, "a", &mut vals);
        let search_sql = if let Some(p) = pat {
            vals.push(Value::Text(p.to_owned()));
            let idx = vals.len();
            format!(
                "AND (LOWER(a.title) LIKE ?{idx} ESCAPE '\\' \
                 OR LOWER(ap.display_name) LIKE ?{idx} ESCAPE '\\' \
                 OR LOWER(COALESCE(p.name, '')) LIKE ?{idx} ESCAPE '\\')"
            )
        } else {
            String::new()
        };
        vals.push(Value::Integer(i64::from(limit) + 1));
        let lim_idx = vals.len();

        let sql = format!(
            "SELECT a.id, ap.app_key, ap.display_name, a.title, a.started_at, a.ended_at, \
                    a.end_reason, a.session_id, a.project_id, p.name \
             FROM activities a \
             JOIN applications ap ON ap.id = a.application_id \
             LEFT JOIN projects p ON p.id = a.project_id \
             WHERE ({rc}) {search_sql} \
             ORDER BY a.started_at DESC, a.id DESC \
             LIMIT ?{lim_idx}"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let mut rows = stmt.query(params_from_iter(vals)).map_err(db_err)?;
        let mut count = 0_u32;
        while let Some(r) = rows.next().map_err(db_err)? {
            count += 1;
            if count > limit {
                builder.truncated = true;
                break;
            }
            let aid: i64 = r.get(0).map_err(db_err)?;
            let app_key: String = r.get(1).map_err(db_err)?;
            let app_name: String = r.get(2).map_err(db_err)?;
            let title: String = r.get(3).map_err(db_err)?;
            let started_at: i64 = r.get(4).map_err(db_err)?;
            let ended_at: Option<i64> = r.get(5).map_err(db_err)?;
            let end_reason: Option<String> = r.get(6).map_err(db_err)?;
            let session_id: i64 = r.get(7).map_err(db_err)?;
            let project_id: Option<i64> = r.get(8).map_err(db_err)?;
            let project_name: Option<String> = r.get(9).map_err(db_err)?;

            let duration = (ended_at.unwrap_or(now.0) - started_at).max(0);
            let label = if title.trim().is_empty() {
                format!("{app_name} (no title)")
            } else {
                title.clone()
            };
            let mut metadata = vec![
                GraphMeta {
                    key: "Application".into(),
                    value: app_name.clone(),
                },
                GraphMeta {
                    key: "Session".into(),
                    value: format!("#{session_id}"),
                },
            ];
            if let Some(pname) = project_name {
                metadata.push(GraphMeta {
                    key: "Project".into(),
                    value: pname,
                });
            }
            if let Some(reason) = end_reason {
                metadata.push(GraphMeta {
                    key: "End reason".into(),
                    value: reason,
                });
            }

            builder.insert_node(GraphNode {
                id: activity_node_id(aid),
                kind: GraphNodeKind::Activity,
                label,
                subtitle: Some(app_name),
                app_id: Some(app_key),
                timestamp: Some(Timestamp(started_at)),
                activity_id: Some(aid),
                session_id: Some(session_id),
                project_id,
                count: 1,
                active_ms: duration,
                expandable: true,
                metadata,
            });
        }
        Ok(())
    }

    fn expand_focus_node(
        &self,
        builder: &mut GraphBuilder,
        focus_id: &str,
        filter: &GraphFilter,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        if let Some(app_key) = focus_id.strip_prefix("app:") {
            self.expand_app(builder, app_key, filter.start, filter.end, limit, now)?;
        } else if let Some(raw_id) = focus_id.strip_prefix("project:") {
            if let Ok(pid) = raw_id.parse::<i64>() {
                self.expand_project(builder, pid, filter.start, filter.end, limit, now)?;
            }
        } else if let Some(domain) = focus_id.strip_prefix("website:") {
            self.expand_website(builder, domain, filter.start, filter.end, limit, now)?;
        } else if let Some(raw_id) = focus_id.strip_prefix("session:") {
            if let Ok(sid) = raw_id.parse::<i64>() {
                self.expand_session(builder, sid, filter.start, filter.end, limit, now)?;
            }
        } else if let Some(raw_id) = focus_id.strip_prefix("activity:") {
            if let Ok(aid) = raw_id.parse::<i64>() {
                self.expand_activity(builder, aid, limit, now)?;
            }
        } else if let Some(norm_folder) = focus_id.strip_prefix("folder:") {
            self.expand_folder(builder, norm_folder, filter.start, filter.end, limit)?;
        } else if let Some(norm_file) = focus_id.strip_prefix("file:") {
            self.expand_file(builder, norm_file, filter.start, filter.end, limit, now)?;
        } else if let Some(url) = focus_id.strip_prefix("page:") {
            self.expand_browser_item(builder, url, None, filter.start, filter.end, limit, now)?;
        } else if let Some(rest) = focus_id.strip_prefix("search:")
            && let Some((url, title)) = rest.split_once('|')
        {
            self.expand_browser_item(
                builder,
                url,
                Some(title),
                filter.start,
                filter.end,
                limit,
                now,
            )?;
        }
        Ok(())
    }

    fn expand_app(
        &self,
        builder: &mut GraphBuilder,
        app_key: &str,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        self.load_one_app(builder, app_key, now)?;
        // Projects linked to this app.
        let mut p_vals = vec![Value::Text(app_key.to_owned())];
        let rc = range_clause_activity(start, end, "a", &mut p_vals);
        p_vals.push(Value::Integer(i64::from(limit)));
        let mut p_stmt = self
            .conn
            .prepare(&format!(
                "SELECT DISTINCT a.project_id FROM activities a \
                 JOIN applications ap ON ap.id = a.application_id \
                 WHERE ap.app_key = ?1 AND a.project_id IS NOT NULL AND ({rc}) LIMIT ?{}",
                p_vals.len()
            ))
            .map_err(db_err)?;
        let pids: Vec<i64> = p_stmt
            .query_map(params_from_iter(p_vals), |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for pid in pids {
            self.load_one_project(builder, pid, now)?;
        }

        // Sessions linked to this app.
        let mut s_vals = vec![Value::Text(app_key.to_owned())];
        let rc = range_clause_activity(start, end, "a", &mut s_vals);
        s_vals.push(Value::Integer(i64::from(limit)));
        let mut s_stmt = self
            .conn
            .prepare(&format!(
                "SELECT DISTINCT a.session_id FROM activities a \
                 JOIN applications ap ON ap.id = a.application_id \
                 WHERE ap.app_key = ?1 AND ({rc}) ORDER BY a.started_at DESC LIMIT ?{}",
                s_vals.len()
            ))
            .map_err(db_err)?;
        let sids: Vec<i64> = s_stmt
            .query_map(params_from_iter(s_vals), |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for sid in sids {
            self.load_one_session(builder, sid, now)?;
        }

        // Recent activities for this app.
        let mut a_vals = vec![Value::Text(app_key.to_owned())];
        let rc = range_clause_activity(start, end, "a", &mut a_vals);
        a_vals.push(Value::Integer(i64::from(limit)));
        let mut a_stmt = self
            .conn
            .prepare(&format!(
                "SELECT a.id FROM activities a \
                 JOIN applications ap ON ap.id = a.application_id \
                 WHERE ap.app_key = ?1 AND ({rc}) ORDER BY a.started_at DESC, a.id DESC LIMIT ?{}",
                a_vals.len()
            ))
            .map_err(db_err)?;
        let aids: Vec<i64> = a_stmt
            .query_map(params_from_iter(a_vals), |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for aid in aids {
            self.load_one_activity(builder, aid, now)?;
        }

        // Websites visited during activities of this app or matching browser exe.
        let mut b_vals = vec![Value::Text(app_key.to_owned())];
        let rc_b = range_clause_point(start, end, "b.occurred_at", &mut b_vals);
        let browser_match = if app_key.starts_with("chrome") {
            "OR b.browser = 'chrome'"
        } else {
            ""
        };
        b_vals.push(Value::Integer(i64::from(limit)));
        let mut b_stmt = self
            .conn
            .prepare(&format!(
                "SELECT DISTINCT b.domain FROM browser_events b \
                 LEFT JOIN activities a ON a.id = b.activity_id \
                 LEFT JOIN applications ap ON ap.id = a.application_id \
                 WHERE b.domain <> '' AND ({rc_b}) AND (ap.app_key = ?1 {browser_match}) \
                 LIMIT ?{}",
                b_vals.len()
            ))
            .map_err(db_err)?;
        let domains: Vec<String> = b_stmt
            .query_map(params_from_iter(b_vals), |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for dom in domains {
            self.load_one_website(builder, &dom, start, end)?;
        }
        Ok(())
    }

    fn expand_project(
        &self,
        builder: &mut GraphBuilder,
        pid: i64,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        self.load_one_project(builder, pid, now)?;
        let mut a_vals = vec![Value::Integer(pid)];
        let rc = range_clause_activity(start, end, "a", &mut a_vals);
        a_vals.push(Value::Integer(i64::from(limit)));
        let mut app_stmt = self
            .conn
            .prepare(&format!(
                "SELECT DISTINCT ap.app_key FROM activities a \
                 JOIN applications ap ON ap.id = a.application_id \
                 WHERE a.project_id = ?1 AND ({rc}) LIMIT ?{}",
                a_vals.len()
            ))
            .map_err(db_err)?;
        let app_keys: Vec<String> = app_stmt
            .query_map(params_from_iter(a_vals), |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for key in app_keys {
            self.load_one_app(builder, &key, now)?;
        }

        let mut act_vals = vec![Value::Integer(pid)];
        let rc = range_clause_activity(start, end, "a", &mut act_vals);
        act_vals.push(Value::Integer(i64::from(limit)));
        let mut act_stmt = self
            .conn
            .prepare(&format!(
                "SELECT a.id FROM activities a WHERE a.project_id = ?1 AND ({rc}) \
                 ORDER BY a.started_at DESC LIMIT ?{}",
                act_vals.len()
            ))
            .map_err(db_err)?;
        let aids: Vec<i64> = act_stmt
            .query_map(params_from_iter(act_vals), |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for aid in aids {
            self.load_one_activity(builder, aid, now)?;
        }

        let mut f_vals = vec![Value::Integer(pid)];
        let rc_f = range_clause_point(start, end, "f.occurred_at", &mut f_vals);
        f_vals.push(Value::Integer(i64::from(limit)));
        let mut f_stmt = self
            .conn
            .prepare(&format!(
                "SELECT DISTINCT f.path FROM file_events f \
                 WHERE f.project_id = ?1 AND ({rc_f}) ORDER BY f.occurred_at DESC LIMIT ?{}",
                f_vals.len()
            ))
            .map_err(db_err)?;
        let paths_vec: Vec<String> = f_stmt
            .query_map(params_from_iter(f_vals), |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for p in paths_vec {
            self.load_one_file(builder, &p)?;
            if let Some(dir) = parent_dir_display(&p) {
                load_one_folder(builder, &dir);
            }
        }
        Ok(())
    }

    fn expand_website(
        &self,
        builder: &mut GraphBuilder,
        domain: &str,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        self.load_one_website(builder, domain, start, end)?;
        let mut vals = vec![Value::Text(domain.to_owned())];
        let rc = range_clause_point(start, end, "b.occurred_at", &mut vals);
        vals.push(Value::Integer(i64::from(limit)));
        let sql = format!(
            "SELECT b.url, b.domain, b.title, b.browser, COUNT(*) AS visits, \
                    MAX(b.occurred_at) AS last_at, MAX(b.session_id), MAX(b.activity_id) \
             FROM browser_events b WHERE LOWER(b.domain) = LOWER(?1) AND ({rc}) \
             GROUP BY b.url, b.title ORDER BY last_at DESC LIMIT ?{}",
            vals.len()
        );
        let mut stmt = self.conn.prepare(&sql).map_err(db_err)?;
        let rows = stmt
            .query_map(params_from_iter(vals), |r| {
                Ok(BrowserAggRow {
                    url: r.get(0)?,
                    domain: r.get(1)?,
                    title: r.get(2)?,
                    browser: r.get(3)?,
                    visits: r.get(4)?,
                    last_at: r.get(5)?,
                    session_id: r.get(6)?,
                    activity_id: r.get(7)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;

        for row in rows {
            for key in browser_app_keys(&row.browser) {
                self.load_one_app(builder, key, now)?;
            }
            if let Some(sid) = row.session_id {
                self.load_one_session(builder, sid, now)?;
            }
            if let Some(aid) = row.activity_id {
                self.load_one_activity(builder, aid, now)?;
            }
            self.insert_browser_agg_node(builder, row);
        }
        Ok(())
    }

    fn expand_session(
        &self,
        builder: &mut GraphBuilder,
        sid: i64,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        self.load_one_session(builder, sid, now)?;
        let mut app_stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT ap.app_key FROM activities a \
                 JOIN applications ap ON ap.id = a.application_id WHERE a.session_id = ?1 LIMIT ?2",
            )
            .map_err(db_err)?;
        let apps: Vec<String> = app_stmt
            .query_map(params![sid, limit], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for key in apps {
            self.load_one_app(builder, &key, now)?;
        }

        let mut act_stmt = self
            .conn
            .prepare(
                "SELECT id FROM activities WHERE session_id = ?1 ORDER BY started_at DESC LIMIT ?2",
            )
            .map_err(db_err)?;
        let aids: Vec<i64> = act_stmt
            .query_map(params![sid, limit], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for aid in aids {
            self.load_one_activity(builder, aid, now)?;
        }

        let mut f_vals = vec![Value::Integer(sid)];
        let rc_f = range_clause_point(start, end, "occurred_at", &mut f_vals);
        f_vals.push(Value::Integer(i64::from(limit)));
        let mut f_stmt = self
            .conn
            .prepare(&format!(
                "SELECT DISTINCT path FROM file_events WHERE session_id = ?1 AND ({rc_f}) LIMIT ?{}",
                f_vals.len()
            ))
            .map_err(db_err)?;
        let files: Vec<String> = f_stmt
            .query_map(params_from_iter(f_vals), |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for p in files {
            self.load_one_file(builder, &p)?;
        }

        let mut b_vals = vec![Value::Integer(sid)];
        let rc_b = range_clause_point(start, end, "occurred_at", &mut b_vals);
        b_vals.push(Value::Integer(i64::from(limit)));
        let mut b_stmt = self
            .conn
            .prepare(&format!(
                "SELECT url, domain, title, browser, COUNT(*), MAX(occurred_at), \
                        MAX(session_id), MAX(activity_id) \
                 FROM browser_events WHERE session_id = ?1 AND ({rc_b}) \
                 GROUP BY url, title ORDER BY 6 DESC LIMIT ?{}",
                b_vals.len()
            ))
            .map_err(db_err)?;
        let brows = b_stmt
            .query_map(params_from_iter(b_vals), |r| {
                Ok(BrowserAggRow {
                    url: r.get(0)?,
                    domain: r.get(1)?,
                    title: r.get(2)?,
                    browser: r.get(3)?,
                    visits: r.get(4)?,
                    last_at: r.get(5)?,
                    session_id: r.get(6)?,
                    activity_id: r.get(7)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        for row in brows {
            let dom = row.domain.clone();
            self.insert_browser_agg_node(builder, row);
            if !dom.is_empty() {
                self.load_one_website(builder, &dom, start, end)?;
            }
        }
        Ok(())
    }

    fn expand_activity(
        &self,
        builder: &mut GraphBuilder,
        aid: i64,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        self.load_one_activity(builder, aid, now)?;
        let Some(act) = self.get_activity(aid)? else {
            return Ok(());
        };
        self.load_one_app(builder, &act.app_id, now)?;
        self.load_one_session(builder, act.session_id, now)?;
        if let Some(pid) = act.project_id {
            self.load_one_project(builder, pid, now)?;
        }
        let mut b_stmt = self
            .conn
            .prepare(
                "SELECT url, domain, title, browser, COUNT(*), MAX(occurred_at), \
                        MAX(session_id), MAX(activity_id) \
                 FROM browser_events WHERE activity_id = ?1 \
                 GROUP BY url, title ORDER BY 6 DESC LIMIT ?2",
            )
            .map_err(db_err)?;
        let brows = b_stmt
            .query_map(params![aid, limit], |r| {
                Ok(BrowserAggRow {
                    url: r.get(0)?,
                    domain: r.get(1)?,
                    title: r.get(2)?,
                    browser: r.get(3)?,
                    visits: r.get(4)?,
                    last_at: r.get(5)?,
                    session_id: r.get(6)?,
                    activity_id: r.get(7)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;
        for row in brows {
            let dom = row.domain.clone();
            self.insert_browser_agg_node(builder, row);
            if !dom.is_empty() {
                self.load_one_website(builder, &dom, None, None)?;
            }
        }
        Ok(())
    }

    fn expand_folder(
        &self,
        builder: &mut GraphBuilder,
        norm_folder: &str,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        limit: u32,
    ) -> CoreResult<()> {
        load_one_folder(builder, norm_folder);
        let mut vals = Vec::new();
        let rc = range_clause_point(start, end, "f.occurred_at", &mut vals);
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT DISTINCT f.path, f.project_id FROM file_events f WHERE ({rc}) \
                 ORDER BY f.occurred_at DESC LIMIT 500"
            ))
            .map_err(db_err)?;
        let rows: Vec<(String, Option<i64>)> = stmt
            .query_map(params_from_iter(vals), |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;

        let mut added = 0_u32;
        for (path, pid) in rows {
            if paths::is_within(&path, norm_folder) {
                if let Some(parent) = parent_dir_display(&path) {
                    let norm_p = paths::normalize(&parent);
                    if norm_p == norm_folder {
                        self.load_one_file(builder, &path)?;
                        added += 1;
                    } else {
                        load_one_folder(builder, &parent);
                        self.load_one_file(builder, &path)?;
                        added += 1;
                    }
                }
                if let Some(p) = pid {
                    let _ = self.load_one_project(builder, p, Timestamp::now());
                }
                if added >= limit {
                    break;
                }
            }
        }
        Ok(())
    }

    fn expand_file(
        &self,
        builder: &mut GraphBuilder,
        norm_file: &str,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        _limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let rc = range_clause_point(start, end, "occurred_at", &mut vals);
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT DISTINCT path, project_id, session_id FROM file_events WHERE ({rc}) \
                 ORDER BY occurred_at DESC LIMIT 500"
            ))
            .map_err(db_err)?;
        let rows: Vec<(String, Option<i64>, Option<i64>)> = stmt
            .query_map(params_from_iter(vals), |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for (path, pid, sid) in rows {
            if paths::normalize(&path) == norm_file {
                self.load_one_file(builder, &path)?;
                if let Some(dir) = parent_dir_display(&path) {
                    load_one_folder(builder, &dir);
                }
                if let Some(p) = pid {
                    self.load_one_project(builder, p, now)?;
                }
                if let Some(s) = sid {
                    self.load_one_session(builder, s, now)?;
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_browser_item(
        &self,
        builder: &mut GraphBuilder,
        url: &str,
        title: Option<&str>,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
        limit: u32,
        now: Timestamp,
    ) -> CoreResult<()> {
        let mut vals = vec![Value::Text(url.to_owned())];
        let title_sql = if let Some(t) = title {
            vals.push(Value::Text(t.to_owned()));
            format!("AND title = ?{}", vals.len())
        } else {
            String::new()
        };
        let rc = range_clause_point(start, end, "occurred_at", &mut vals);
        vals.push(Value::Integer(i64::from(limit)));
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT domain, browser, session_id, activity_id FROM browser_events \
                 WHERE url = ?1 {title_sql} AND ({rc}) ORDER BY occurred_at DESC LIMIT ?{}",
                vals.len()
            ))
            .map_err(db_err)?;
        let rows: Vec<(String, String, Option<i64>, Option<i64>)> = stmt
            .query_map(params_from_iter(vals), |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for (domain, browser, sid, aid) in rows {
            if !domain.is_empty() {
                self.load_one_website(builder, &domain, start, end)?;
            }
            for key in browser_app_keys(&browser) {
                self.load_one_app(builder, key, now)?;
            }
            if let Some(s) = sid {
                self.load_one_session(builder, s, now)?;
            }
            if let Some(a) = aid {
                self.load_one_activity(builder, a, now)?;
            }
        }
        Ok(())
    }

    fn insert_browser_agg_node(&self, builder: &mut GraphBuilder, row: BrowserAggRow) {
        let _ = self;
        let is_search = is_search_browser_event(&row.domain, &row.url, &row.title);
        let id = if is_search {
            search_node_id(&row.url, &row.title)
        } else {
            page_node_id(&row.url)
        };
        let label = if row.title.trim().is_empty() {
            row.url.clone()
        } else {
            row.title.clone()
        };
        builder.insert_node(GraphNode {
            id,
            kind: if is_search {
                GraphNodeKind::Search
            } else {
                GraphNodeKind::Page
            },
            label,
            subtitle: Some(row.domain.clone()),
            app_id: None,
            timestamp: Some(Timestamp(row.last_at)),
            activity_id: row.activity_id,
            session_id: row.session_id,
            project_id: None,
            count: row.visits,
            active_ms: 0,
            expandable: true,
            metadata: vec![
                GraphMeta {
                    key: "Domain".into(),
                    value: row.domain,
                },
                GraphMeta {
                    key: "Sanitized URL".into(),
                    value: row.url,
                },
                GraphMeta {
                    key: "Browser".into(),
                    value: row.browser,
                },
                GraphMeta {
                    key: "Visits".into(),
                    value: row.visits.to_string(),
                },
            ],
        });
    }

    fn load_one_app(
        &self,
        builder: &mut GraphBuilder,
        app_key: &str,
        now: Timestamp,
    ) -> CoreResult<()> {
        let id = app_node_id(app_key);
        if builder.nodes.contains_key(&id) {
            return Ok(());
        }
        let row: Option<OneAppRow> = self
            .conn
            .query_row(
                "SELECT ap.display_name, ap.exe_path, ap.first_seen_at, \
                        COUNT(a.id), COALESCE(SUM(MAX(0, COALESCE(a.ended_at, ?2) - a.started_at)), 0), \
                        MAX(a.started_at) \
                 FROM applications ap \
                 LEFT JOIN activities a ON a.application_id = ap.id \
                 WHERE ap.app_key = ?1 GROUP BY ap.id",
                params![app_key, now.0],
                |r| {
                    Ok(OneAppRow {
                        display_name: r.get(0)?,
                        exe_path: r.get(1)?,
                        first_seen: r.get(2)?,
                        act_count: r.get(3)?,
                        total_ms: r.get(4)?,
                        last_at: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(db_err)?;
        if let Some(app) = row {
            let mut metadata = vec![
                GraphMeta {
                    key: "Executable".into(),
                    value: app_key.to_owned(),
                },
                GraphMeta {
                    key: "Activities".into(),
                    value: app.act_count.to_string(),
                },
            ];
            if let Some(path) = app.exe_path {
                metadata.push(GraphMeta {
                    key: "Path".into(),
                    value: path,
                });
            }
            builder.insert_node(GraphNode {
                id,
                kind: GraphNodeKind::Application,
                label: app.display_name,
                subtitle: Some(app_key.to_owned()),
                app_id: Some(app_key.to_owned()),
                timestamp: Some(Timestamp(app.last_at.unwrap_or(app.first_seen))),
                activity_id: None,
                session_id: None,
                project_id: None,
                count: app.act_count.max(1),
                active_ms: app.total_ms,
                expandable: true,
                metadata,
            });
        }
        Ok(())
    }

    fn load_one_project(
        &self,
        builder: &mut GraphBuilder,
        pid: i64,
        now: Timestamp,
    ) -> CoreResult<()> {
        let id = project_node_id(pid);
        if builder.nodes.contains_key(&id) {
            return Ok(());
        }
        let Some(p) = self.get_project(pid)? else {
            return Ok(());
        };
        let (act_count, active_ms, last_at): (i64, i64, Option<i64>) = self
            .conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(MAX(0, COALESCE(ended_at, ?2) - started_at)), 0), MAX(started_at) \
                 FROM activities WHERE project_id = ?1",
                params![pid, now.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(db_err)?;
        let file_count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM file_events WHERE project_id = ?1",
                [pid],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        builder.insert_node(GraphNode {
            id,
            kind: GraphNodeKind::Project,
            label: p.name,
            subtitle: Some(p.root_path.clone()),
            app_id: None,
            timestamp: Some(Timestamp(last_at.unwrap_or(p.created_at.0))),
            activity_id: None,
            session_id: None,
            project_id: Some(pid),
            count: (act_count + file_count).max(1),
            active_ms,
            expandable: true,
            metadata: vec![
                GraphMeta {
                    key: "Root folder".into(),
                    value: p.root_path,
                },
                GraphMeta {
                    key: "Activities".into(),
                    value: act_count.to_string(),
                },
                GraphMeta {
                    key: "File events".into(),
                    value: file_count.to_string(),
                },
            ],
        });
        Ok(())
    }

    fn load_one_website(
        &self,
        builder: &mut GraphBuilder,
        domain: &str,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) -> CoreResult<()> {
        let id = website_node_id(domain);
        if builder.nodes.contains_key(&id) {
            return Ok(());
        }
        let mut vals = vec![Value::Text(domain.to_owned())];
        let rc = range_clause_point(start, end, "occurred_at", &mut vals);
        let row: Option<(i64, i64, i64)> = self
            .conn
            .query_row(
                &format!(
                    "SELECT COUNT(*), COUNT(DISTINCT url), MAX(occurred_at) \
                     FROM browser_events WHERE LOWER(domain) = LOWER(?1) AND ({rc})"
                ),
                params_from_iter(vals),
                |r| {
                    let c: i64 = r.get(0)?;
                    let u: i64 = r.get(1)?;
                    let t: Option<i64> = r.get(2)?;
                    Ok((c, u, t.unwrap_or(0)))
                },
            )
            .optional()
            .map_err(db_err)?;
        if let Some((visits, pages, last_at)) = row
            && visits > 0
        {
            builder.insert_node(GraphNode {
                id,
                kind: GraphNodeKind::Website,
                label: domain.to_owned(),
                subtitle: Some(format!("{pages} pages · {visits} visits")),
                app_id: None,
                timestamp: Some(Timestamp(last_at)),
                activity_id: None,
                session_id: None,
                project_id: None,
                count: visits,
                active_ms: 0,
                expandable: true,
                metadata: vec![
                    GraphMeta {
                        key: "Domain".into(),
                        value: domain.to_owned(),
                    },
                    GraphMeta {
                        key: "Visits".into(),
                        value: visits.to_string(),
                    },
                    GraphMeta {
                        key: "Unique pages".into(),
                        value: pages.to_string(),
                    },
                ],
            });
        }
        Ok(())
    }

    fn load_one_session(
        &self,
        builder: &mut GraphBuilder,
        sid: i64,
        now: Timestamp,
    ) -> CoreResult<()> {
        let id = session_node_id(sid);
        if builder.nodes.contains_key(&id) {
            return Ok(());
        }
        let row: Option<(i64, Option<String>, i64, i64)> = self
            .conn
            .query_row(
                "SELECT s.started_at, s.end_reason, \
                        (SELECT COUNT(*) FROM activities a WHERE a.session_id = s.id), \
                        (SELECT COALESCE(SUM(MAX(0, COALESCE(a.ended_at, ?2) - a.started_at)), 0) \
                           FROM activities a WHERE a.session_id = s.id) \
                 FROM sessions s WHERE s.id = ?1",
                params![sid, now.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(db_err)?;
        if let Some((started_at, end_reason, act_count, active_ms)) = row {
            builder.insert_node(GraphNode {
                id,
                kind: GraphNodeKind::Session,
                label: format!("Session #{sid}"),
                subtitle: end_reason.or_else(|| Some("In progress".into())),
                app_id: None,
                timestamp: Some(Timestamp(started_at)),
                activity_id: None,
                session_id: Some(sid),
                project_id: None,
                count: act_count.max(1),
                active_ms,
                expandable: true,
                metadata: vec![
                    GraphMeta {
                        key: "Session".into(),
                        value: format!("#{sid}"),
                    },
                    GraphMeta {
                        key: "Activities".into(),
                        value: act_count.to_string(),
                    },
                ],
            });
        }
        Ok(())
    }

    fn load_one_activity(
        &self,
        builder: &mut GraphBuilder,
        aid: i64,
        now: Timestamp,
    ) -> CoreResult<()> {
        let id = activity_node_id(aid);
        if builder.nodes.contains_key(&id) {
            return Ok(());
        }
        if let Some(a) = self.get_activity(aid)? {
            let dur = (a.ended_at.unwrap_or(now).0 - a.started_at.0).max(0);
            let label = if a.title.trim().is_empty() {
                format!("{} (no title)", a.app_name)
            } else {
                a.title
            };
            builder.insert_node(GraphNode {
                id,
                kind: GraphNodeKind::Activity,
                label,
                subtitle: Some(a.app_name.clone()),
                app_id: Some(a.app_id),
                timestamp: Some(a.started_at),
                activity_id: Some(a.id),
                session_id: Some(a.session_id),
                project_id: a.project_id,
                count: 1,
                active_ms: dur,
                expandable: true,
                metadata: vec![
                    GraphMeta {
                        key: "Application".into(),
                        value: a.app_name,
                    },
                    GraphMeta {
                        key: "Session".into(),
                        value: format!("#{}", a.session_id),
                    },
                ],
            });
        }
        Ok(())
    }

    fn load_one_file(&self, builder: &mut GraphBuilder, file_path: &str) -> CoreResult<()> {
        let id = file_node_id(file_path);
        if builder.nodes.contains_key(&id) {
            return Ok(());
        }
        let row: Option<OneFileRow> = self
            .conn
            .query_row(
                "SELECT change, COUNT(*), MAX(occurred_at), MAX(project_id), MAX(session_id) \
                 FROM file_events WHERE path = ?1",
                [file_path],
                |r| {
                    Ok(OneFileRow {
                        change: r.get(0)?,
                        events: r.get(1)?,
                        last_at: r.get(2)?,
                        project_id: r.get(3)?,
                        session_id: r.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(db_err)?;
        if let Some(f) = row
            && f.events > 0
        {
            builder.insert_node(GraphNode {
                id,
                kind: GraphNodeKind::File,
                label: path_basename(file_path),
                subtitle: Some(f.change.clone()),
                app_id: None,
                timestamp: Some(Timestamp(f.last_at)),
                activity_id: None,
                session_id: f.session_id,
                project_id: f.project_id,
                count: f.events,
                active_ms: 0,
                expandable: true,
                metadata: vec![
                    GraphMeta {
                        key: "Path".into(),
                        value: file_path.to_owned(),
                    },
                    GraphMeta {
                        key: "Last change".into(),
                        value: f.change,
                    },
                    GraphMeta {
                        key: "File events".into(),
                        value: f.events.to_string(),
                    },
                ],
            });
        }
        Ok(())
    }

    /// Connect all currently loaded nodes using only recorded SQLite links.
    fn connect_present_nodes(
        &self,
        builder: &mut GraphBuilder,
        filter: &GraphFilter,
    ) -> CoreResult<()> {
        let present: HashSet<String> = builder.nodes.keys().cloned().collect();
        self.connect_activity_edges(builder, &present, filter.start, filter.end)?;
        self.connect_browser_edges(builder, &present, filter.start, filter.end)?;
        self.connect_file_and_folder_edges(builder, &present, filter.start, filter.end)?;
        Ok(())
    }

    fn connect_activity_edges(
        &self,
        builder: &mut GraphBuilder,
        present: &HashSet<String>,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) -> CoreResult<()> {
        // Application -> Session & Application -> Project (aggregated over stored activities).
        let mut vals = Vec::new();
        let rc = range_clause_activity(start, end, "a", &mut vals);
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT ap.app_key, a.session_id, COUNT(*) \
                 FROM activities a JOIN applications ap ON ap.id = a.application_id \
                 WHERE ({rc}) GROUP BY ap.app_key, a.session_id"
            ))
            .map_err(db_err)?;
        let mut rows = stmt.query(params_from_iter(vals)).map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let app_key: String = r.get(0).map_err(db_err)?;
            let sid: i64 = r.get(1).map_err(db_err)?;
            let cnt: i64 = r.get(2).map_err(db_err)?;
            let src = app_node_id(&app_key);
            let dst = session_node_id(sid);
            if present.contains(&src) && present.contains(&dst) {
                builder.insert_edge(src, dst, GraphEdgeKind::UsedInSession, "used in", cnt);
            }
        }

        let mut p_vals = Vec::new();
        let rc_p = range_clause_activity(start, end, "a", &mut p_vals);
        let mut p_stmt = self
            .conn
            .prepare(&format!(
                "SELECT ap.app_key, a.project_id, COUNT(*) \
                 FROM activities a JOIN applications ap ON ap.id = a.application_id \
                 WHERE a.project_id IS NOT NULL AND ({rc_p}) GROUP BY ap.app_key, a.project_id"
            ))
            .map_err(db_err)?;
        let mut p_rows = p_stmt.query(params_from_iter(p_vals)).map_err(db_err)?;
        while let Some(r) = p_rows.next().map_err(db_err)? {
            let app_key: String = r.get(0).map_err(db_err)?;
            let pid: i64 = r.get(1).map_err(db_err)?;
            let cnt: i64 = r.get(2).map_err(db_err)?;
            let src = app_node_id(&app_key);
            let dst = project_node_id(pid);
            if present.contains(&src) && present.contains(&dst) {
                builder.insert_edge(src, dst, GraphEdgeKind::WorkedOnProject, "worked on", cnt);
            }
        }

        // Activity -> Application, Session, Project (direct FK links on loaded activity nodes).
        let activity_nodes: Vec<ActivityLinkRef> = builder
            .nodes
            .values()
            .filter(|n| n.kind == GraphNodeKind::Activity)
            .map(|n| ActivityLinkRef {
                id: n.id.clone(),
                app_id: n.app_id.clone(),
                session_id: n.session_id,
                project_id: n.project_id,
            })
            .collect();
        for act in activity_nodes {
            if let Some(key) = act.app_id {
                let app = app_node_id(&key);
                if present.contains(&app) {
                    builder.insert_edge(
                        app,
                        act.id.clone(),
                        GraphEdgeKind::RecordedActivity,
                        "activity",
                        1,
                    );
                }
            }
            if let Some(s) = act.session_id {
                let sess = session_node_id(s);
                if present.contains(&sess) {
                    builder.insert_edge(
                        sess,
                        act.id.clone(),
                        GraphEdgeKind::RecordedActivity,
                        "contains",
                        1,
                    );
                }
            }
            if let Some(p) = act.project_id {
                let proj = project_node_id(p);
                if present.contains(&proj) {
                    builder.insert_edge(act.id, proj, GraphEdgeKind::WorkedOnProject, "project", 1);
                }
            }
        }
        Ok(())
    }

    fn connect_browser_edges(
        &self,
        builder: &mut GraphBuilder,
        present: &HashSet<String>,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let rc = range_clause_point(start, end, "b.occurred_at", &mut vals);
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT b.url, b.domain, b.title, b.browser, b.session_id, b.activity_id, ap.app_key, COUNT(*) \
                 FROM browser_events b \
                 LEFT JOIN activities a ON a.id = b.activity_id \
                 LEFT JOIN applications ap ON ap.id = a.application_id \
                 WHERE ({rc}) \
                 GROUP BY b.url, b.domain, b.title, b.browser, b.session_id, b.activity_id, ap.app_key"
            ))
            .map_err(db_err)?;
        let mut rows = stmt.query(params_from_iter(vals)).map_err(db_err)?;
        while let Some(r) = rows.next().map_err(db_err)? {
            let url: String = r.get(0).map_err(db_err)?;
            let domain: String = r.get(1).map_err(db_err)?;
            let title: String = r.get(2).map_err(db_err)?;
            let browser: String = r.get(3).map_err(db_err)?;
            let sid: Option<i64> = r.get(4).map_err(db_err)?;
            let aid: Option<i64> = r.get(5).map_err(db_err)?;
            let act_app: Option<String> = r.get(6).map_err(db_err)?;
            let visits: i64 = r.get(7).map_err(db_err)?;

            let is_search = is_search_browser_event(&domain, &url, &title);
            let target_id = if is_search {
                search_node_id(&url, &title)
            } else {
                page_node_id(&url)
            };
            let site_id = website_node_id(&domain);

            // Browser App -> Website.
            if !domain.is_empty() && present.contains(&site_id) {
                if let Some(app_key) = act_app.as_ref() {
                    let app_id = app_node_id(app_key);
                    if present.contains(&app_id) {
                        builder.insert_edge(
                            app_id,
                            site_id.clone(),
                            GraphEdgeKind::VisitedWebsite,
                            "visited",
                            visits,
                        );
                    }
                } else {
                    for candidate in browser_app_keys(&browser) {
                        let app_id = app_node_id(candidate);
                        if present.contains(&app_id) {
                            builder.insert_edge(
                                app_id,
                                site_id.clone(),
                                GraphEdgeKind::VisitedWebsite,
                                "visited",
                                visits,
                            );
                        }
                    }
                }
            }

            if present.contains(&target_id) {
                if !domain.is_empty() && present.contains(&site_id) {
                    let (kind, lbl) = if is_search {
                        (GraphEdgeKind::SearchedOn, "searched")
                    } else {
                        (GraphEdgeKind::VisitedPage, "page")
                    };
                    builder.insert_edge(site_id, target_id.clone(), kind, lbl, visits);
                }
                if let Some(a) = aid {
                    let act = activity_node_id(a);
                    if present.contains(&act) {
                        let (kind, lbl) = if is_search {
                            (GraphEdgeKind::SearchedOn, "searched")
                        } else {
                            (GraphEdgeKind::VisitedPage, "opened")
                        };
                        builder.insert_edge(act, target_id.clone(), kind, lbl, visits);
                    }
                }
                if let Some(s) = sid {
                    let sess = session_node_id(s);
                    if present.contains(&sess) {
                        builder.insert_edge(
                            sess,
                            target_id,
                            GraphEdgeKind::ModifiedInSession,
                            "browsed",
                            visits,
                        );
                    }
                }
            }
        }
        Ok(())
    }

    fn connect_file_and_folder_edges(
        &self,
        builder: &mut GraphBuilder,
        present: &HashSet<String>,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) -> CoreResult<()> {
        self.connect_folder_hierarchy_edges(builder, present)?;
        self.connect_file_edges(builder, present, start, end)
    }

    fn connect_folder_hierarchy_edges(
        &self,
        builder: &mut GraphBuilder,
        present: &HashSet<String>,
    ) -> CoreResult<()> {
        let folder_nodes: Vec<(String, String)> = builder
            .nodes
            .values()
            .filter(|n| n.kind == GraphNodeKind::Folder)
            .filter_map(|n| {
                let raw = n.id.strip_prefix("folder:")?;
                Some((n.id.clone(), raw.to_owned()))
            })
            .collect();

        let mut w_stmt = self
            .conn
            .prepare("SELECT value FROM privacy_rules WHERE kind = 'watch_folder'")
            .map_err(db_err)?;
        let watch_roots: Vec<String> = w_stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?
            .into_iter()
            .map(|v| paths::normalize(&v))
            .collect();

        for root in &watch_roots {
            let root_id = format!("folder:{root}");
            if !present.contains(&root_id) {
                continue;
            }
            for (fid, fnorm) in &folder_nodes {
                if fnorm != root && paths::is_within(fnorm, root) {
                    builder.insert_edge(
                        root_id.clone(),
                        fid.clone(),
                        GraphEdgeKind::ContainsFolder,
                        "subfolder",
                        1,
                    );
                }
            }
        }

        let projects = self.list_projects()?;
        for p in &projects {
            let pid = project_node_id(p.id);
            if !present.contains(&pid) {
                continue;
            }
            let p_root = paths::normalize(&p.root_path);
            for (fid, fnorm) in &folder_nodes {
                if paths::is_within(fnorm, &p_root) {
                    builder.insert_edge(
                        pid.clone(),
                        fid.clone(),
                        GraphEdgeKind::ContainsFolder,
                        "folder",
                        1,
                    );
                }
            }
        }
        Ok(())
    }

    fn connect_file_edges(
        &self,
        builder: &mut GraphBuilder,
        present: &HashSet<String>,
        start: Option<Timestamp>,
        end: Option<Timestamp>,
    ) -> CoreResult<()> {
        let mut vals = Vec::new();
        let rc = range_clause_point(start, end, "occurred_at", &mut vals);
        let mut f_stmt = self
            .conn
            .prepare(&format!(
                "SELECT path, project_id, session_id, COUNT(*) \
                 FROM file_events WHERE ({rc}) GROUP BY path, project_id, session_id"
            ))
            .map_err(db_err)?;
        let mut f_rows = f_stmt.query(params_from_iter(vals)).map_err(db_err)?;
        while let Some(r) = f_rows.next().map_err(db_err)? {
            let path: String = r.get(0).map_err(db_err)?;
            let pid: Option<i64> = r.get(1).map_err(db_err)?;
            let sid: Option<i64> = r.get(2).map_err(db_err)?;
            let cnt: i64 = r.get(3).map_err(db_err)?;

            let file_id = file_node_id(&path);
            if !present.contains(&file_id) {
                continue;
            }
            if let Some(dir) = parent_dir_display(&path) {
                let fid = folder_node_id(&dir);
                if present.contains(&fid) {
                    builder.insert_edge(
                        fid,
                        file_id.clone(),
                        GraphEdgeKind::ContainsFile,
                        "contains",
                        cnt,
                    );
                }
            }
            if let Some(p) = pid {
                let proj = project_node_id(p);
                if present.contains(&proj) {
                    builder.insert_edge(
                        proj,
                        file_id.clone(),
                        GraphEdgeKind::ContainsFile,
                        "file",
                        cnt,
                    );
                }
            }
            if let Some(s) = sid {
                let sess = session_node_id(s);
                if present.contains(&sess) {
                    builder.insert_edge(
                        sess,
                        file_id,
                        GraphEdgeKind::ModifiedInSession,
                        "touched",
                        cnt,
                    );
                }
            }
        }
        Ok(())
    }
}

/**
 * Stored records returned by query commands. Mirrors
 * `crates/core/src/records.rs`, `dtm_capture::CaptureStatus` and
 * `dtm_runtime::{CaptureSettings, DatabaseInfo}`. All times are UTC ms.
 */

import type { CaptureState, Timestamp } from "./events";

export interface ActivityRecord {
  id: number;
  app_id: string;
  app_name: string;
  title: string;
  started_at: Timestamp;
  /** `null` while the activity is still in progress. */
  ended_at: Timestamp | null;
  /** `switched`, `idle`, `excluded`, `paused`, `stopped` or `interrupted`. */
  end_reason: string | null;
  session_id: number;
  project_id: number | null;
  project_name: string | null;
}

export interface ApplicationRecord {
  id: number;
  app_id: string;
  display_name: string;
  exe_path: string | null;
  first_seen_at: Timestamp;
}

export interface FileEventRecord {
  id: number;
  occurred_at: Timestamp;
  path: string;
  previous_path: string | null;
  change: string;
  project_id: number | null;
  project_name: string | null;
}

export interface GitEventRecord {
  id: number;
  project_id: number;
  project_name: string;
  /** `commit` or `branch_changed`. */
  kind: string;
  branch: string | null;
  commit_hash: string | null;
  committed_at: Timestamp | null;
  summary: string | null;
  observed_at: Timestamp;
}

export interface ProjectRecord {
  id: number;
  name: string;
  root_path: string;
  git_path: string | null;
  created_at: Timestamp;
}

export type RuleKind = "watch_folder" | "exclude_folder" | "exclude_app" | "exclude_title";

export interface PrivacyRuleRecord {
  id: number;
  kind: RuleKind;
  value: string;
  enabled: boolean;
  created_at: Timestamp;
}

export interface CaptureStatus {
  state: CaptureState;
  since: Timestamp | null;
  last_error: string | null;
  watched_folders: number;
  folder_errors: string[];
}

export interface CaptureSettings {
  poll_interval_ms: number;
  idle_threshold_secs: number;
  session_gap_minutes: number;
}

export interface DatabaseInfo {
  path: string;
  schema_version: number;
  fts5: boolean;
  recovered_from: string | null;
}

/** Rows removed by a deletion command (`dtm_storage::DeletionReport`). */
export interface DeletionReport {
  activities: number;
  sessions: number;
  app_events: number;
  applications: number;
  file_events: number;
  git_events: number;
  browser_events: number;
  screenshots: number;
}

/** Keyset cursor for paging activities (`dtm_core::records::ActivityCursor`). */
export interface ActivityCursor {
  started_at: Timestamp;
  id: number;
}

export interface ActivityPage {
  items: ActivityRecord[];
  next_cursor: ActivityCursor | null;
}

/** Filter for activity queries (`dtm_runtime::ActivityQuery`). */
export interface ActivityQuery {
  start?: number | null;
  end?: number | null;
  app_id?: string | null;
  project_id?: number | null;
  session_id?: number | null;
  text?: string | null;
}

export interface AppShare {
  app_id: string;
  app_name: string;
  active_ms: number;
}

export interface ActivityBucket {
  start: Timestamp;
  end: Timestamp;
  active_ms: number;
  activity_count: number;
  top_apps: AppShare[];
}

export interface SessionRecord {
  id: number;
  started_at: Timestamp;
  ended_at: Timestamp | null;
  end_reason: string | null;
}

export interface SessionSummary extends SessionRecord {
  activity_count: number;
  active_ms: number;
}

export interface BrowserEventRecord {
  id: number;
  occurred_at: Timestamp;
  kind: "navigation" | "activation";
  url: string;
  domain: string;
  title: string;
  browser: string;
  session_id: number | null;
  activity_id: number | null;
}

export interface ScreenshotRecord {
  id: number;
  captured_at: Timestamp;
  width: number;
  height: number;
  session_id: number | null;
  activity_id: number | null;
  app_name: string | null;
  title: string | null;
}

export interface ActivityDetail {
  activity: ActivityRecord;
  exe_path: string | null;
  session: SessionRecord;
  session_index: number;
  session_count: number;
  previous_id: number | null;
  next_id: number | null;
  file_events: FileEventRecord[];
  browser_events: BrowserEventRecord[];
  screenshots: ScreenshotRecord[];
}

export interface BrowserStatus {
  enabled: boolean;
  paused: boolean;
  recording: boolean;
  extension_id: string;
  host_name: string;
  last_event_at: Timestamp | null;
  last_contact_at: Timestamp | null;
  host_registered: boolean;
  /** Unpacked extension shipped with the app, if found. */
  extension_folder: string | null;
}

// ---- Analytics (`dtm_core::records`) ----

export interface AnalyticsTotals {
  /** Measured foreground time; idle time is never part of an activity. */
  active_ms: number;
  /** Part of `active_ms` from activities still open, counted up to now. */
  in_progress_ms: number;
  /** Identifiable idle time (after an idle end, until the next activity). */
  idle_ms: number;
  /** Overlapping time removed so it is not counted twice. */
  overlap_removed_ms: number;
  activity_count: number;
  session_count: number;
  app_count: number;
}

export interface DayUsage {
  start: Timestamp;
  end: Timestamp;
  active_ms: number;
  /** 24 values (local hours). */
  hours: number[];
}

export interface AppUsage {
  app_id: string;
  app_name: string;
  active_ms: number;
  activity_count: number;
  last_seen_at: Timestamp;
}

export interface ProjectUsage {
  project_id: number | null;
  project_name: string | null;
  active_ms: number;
}

/** `visits` is counted; `estimated_ms` is an estimate. */
export interface DomainUsage {
  domain: string;
  visits: number;
  estimated_ms: number;
  last_visit_at: Timestamp;
}

export interface SessionBin {
  min_ms: number;
  max_ms: number | null;
  sessions: number;
  latest_session_id: number | null;
  latest_started_at: Timestamp | null;
}

export interface AnalyticsReport {
  start: Timestamp;
  end: Timestamp;
  totals: AnalyticsTotals;
  days: DayUsage[];
  apps: AppUsage[];
  projects: ProjectUsage[];
  domains: DomainUsage[];
  session_bins: SessionBin[];
}

// ---- Local AI (Phase 3) -----------------------------------------------------

/** Stored AI settings. `endpoint` must be on this computer. */
export interface AiSettings {
  enabled: boolean;
  endpoint: string;
  embedding_model: string;
  language_model: string;
}

export interface ModelInfo {
  name: string;
  size_bytes: number;
  family: string | null;
  parameter_size: string | null;
  /** Best guess: an embedding-only model. */
  embedding: boolean;
}

export interface IndexProgress {
  documents: number;
  embedded: number;
  working: boolean;
  last_error: string | null;
}

export interface AiStatus {
  settings: AiSettings;
  installed: boolean;
  running: boolean;
  version: string | null;
  error: string | null;
  models: ModelInfo[];
  embedding_ready: boolean;
  language_ready: boolean;
  index: IndexProgress;
}

export type SemanticUse = "used" | "off" | "unavailable";

export interface HybridQuery {
  text: string;
  filter: ActivityQuery;
  limit?: number | null;
}

export interface SearchHit {
  activity: ActivityRecord;
  keyword: boolean;
  similarity: number | null;
  matched_text: string | null;
}

export interface HybridResult {
  hits: SearchHit[];
  semantic: SemanticUse;
  notice: string | null;
  took_ms: number;
}

/** A stored record a summary or answer is based on. */
export interface Reference {
  kind: "activity" | "page";
  activity_id: number | null;
  /** When `activity_id` started: the day to open. */
  open_at: Timestamp;
  started_at: Timestamp;
  ended_at: Timestamp | null;
  app_name: string;
  title: string;
  duration_ms: number;
  count: number;
  line: string;
}

export interface AiPoint {
  text: string;
  /** Indexes into `references`. */
  sources: number[];
  supported: boolean;
}

export interface GroundedReply {
  label: string;
  facts: string[];
  references: Reference[];
  points: AiPoint[];
  not_found: boolean;
  warnings: string[];
  model: string | null;
  ai_error: string | null;
  semantic: SemanticUse | null;
  took_ms: number;
}

export interface SummaryRequest {
  filter: ActivityQuery;
  label: string;
  utc_offset_minutes: number;
}

export interface MemoryTurn {
  question: string;
  answer: string;
}

export interface MemoryRequest {
  question: string;
  filter: ActivityQuery;
  label: string;
  utc_offset_minutes: number;
  history: MemoryTurn[];
}

// ---- Maintenance (Phase 4) --------------------------------------------------

export interface RetentionSettings {
  enabled: boolean;
  keep_days: number;
}

export interface RetentionPreview {
  cutoff: Timestamp;
  activities: number;
  browser_events: number;
  file_events: number;
  screenshots: number;
  oldest: Timestamp | null;
}

export interface RetentionRun {
  at: Timestamp;
  cutoff: Timestamp;
  activities: number;
  browser_events: number;
  file_events: number;
  screenshots: number;
  error: string | null;
}

export interface RetentionStatus {
  settings: RetentionSettings;
  last_run: RetentionRun | null;
  preview: RetentionPreview;
}

export interface BackupReport {
  path: string;
  bytes: number;
  took_ms: number;
}

export interface IntegrityReport {
  ok: boolean;
  problems: string[];
  foreign_key_violations: number;
  took_ms: number;
}

// ---- Knowledge Graph -------------------------------------------------------

export type GraphNodeKind =
  | "application"
  | "project"
  | "website"
  | "page"
  | "search"
  | "file"
  | "folder"
  | "session"
  | "activity";

export type GraphEdgeKind =
  | "used_in_session"
  | "recorded_activity"
  | "worked_on_project"
  | "visited_website"
  | "visited_page"
  | "searched_on"
  | "contains_folder"
  | "contains_file"
  | "modified_in_session";

export interface GraphMeta {
  key: string;
  value: string;
}

export interface GraphNode {
  id: string;
  kind: GraphNodeKind;
  label: string;
  subtitle: string | null;
  app_id: string | null;
  timestamp: Timestamp | null;
  activity_id: number | null;
  session_id: number | null;
  project_id: number | null;
  count: number;
  active_ms: number;
  expandable: boolean;
  metadata: GraphMeta[];
}

export interface GraphEdge {
  id: string;
  source: string;
  target: string;
  kind: GraphEdgeKind;
  label: string;
  weight: number;
}

export interface GraphCategoryCounts {
  applications: number;
  projects: number;
  websites: number;
  pages: number;
  searches: number;
  files: number;
  folders: number;
  sessions: number;
  activities: number;
}

export interface KnowledgeGraph {
  nodes: GraphNode[];
  edges: GraphEdge[];
  counts: GraphCategoryCounts;
  truncated: boolean;
}

export interface KnowledgeGraphQuery {
  start?: number | null;
  end?: number | null;
  categories?: GraphNodeKind[];
  search?: string | null;
  focus_node_id?: string | null;
  include_connected?: boolean;
  limit_per_kind?: number | null;
}

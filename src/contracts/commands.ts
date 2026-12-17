/**
 * IPC command contract. Mirrors `src-tauri/src/commands/*` and the
 * permission list in `src-tauri/build.rs`.
 *
 * Folder-selecting commands (`approve_folder`, `exclude_folder`,
 * `register_project`) take no path: the backend opens the native folder
 * dialog and returns `null` if the user cancels.
 */

import type { ActivityEvent, EventSource } from "./events";
import type {
  BackupReport,
  IntegrityReport,
  KnowledgeGraph,
  KnowledgeGraphQuery,
  RetentionPreview,
  RetentionSettings,
  RetentionStatus,
} from "./records";
import type {
  AiSettings,
  AiStatus,
  GroundedReply,
  HybridQuery,
  HybridResult,
  MemoryRequest,
  SummaryRequest,
} from "./records";
import type {
  ActivityRecord,
  ApplicationRecord,
  CaptureSettings,
  CaptureStatus,
  ActivityBucket,
  ActivityCursor,
  ActivityDetail,
  ActivityPage,
  ActivityQuery,
  AnalyticsReport,
  BrowserEventRecord,
  BrowserStatus,
  DatabaseInfo,
  DeletionReport,
  ScreenshotRecord,
  SessionSummary,
  FileEventRecord,
  GitEventRecord,
  PrivacyRuleRecord,
  ProjectRecord,
} from "./records";

export type ErrorCode =
  | "invalid_input"
  | "not_implemented"
  | "unsupported_platform"
  | "privacy_blocked"
  | "storage"
  | "ai_unavailable"
  | "internal";

/** Shape of every command error (`CommandError` in Rust). */
export interface CommandErrorPayload {
  code: ErrorCode;
  message: string;
}

export interface AppInfo {
  name: string;
  version: string;
  platform: string;
  event_schema_version: number;
}

export type Availability = "ready" | "disabled" | "not_implemented" | "unsupported";

export interface SubsystemStatus {
  id: string;
  label: string;
  availability: Availability;
  detail: string;
}

export interface ProductRule {
  id: string;
  text: string;
}

type NoArgs = Record<string, never>;

/** Command name → argument and result types. */
export interface CommandMap {
  // System
  get_app_info: { args: NoArgs; result: AppInfo };
  get_subsystem_status: { args: NoArgs; result: SubsystemStatus[] };
  get_database_info: { args: NoArgs; result: DatabaseInfo };

  // Capture
  get_capture_status: { args: NoArgs; result: CaptureStatus };
  start_capture: { args: NoArgs; result: CaptureStatus };
  pause_capture: { args: NoArgs; result: CaptureStatus };
  resume_capture: { args: NoArgs; result: CaptureStatus };
  stop_capture: { args: NoArgs; result: CaptureStatus };
  get_capture_settings: { args: NoArgs; result: CaptureSettings };
  update_capture_settings: { args: { settings: CaptureSettings }; result: CaptureSettings };

  // Activity
  get_recent_activities: { args: { limit: number }; result: ActivityRecord[] };
  get_activities: {
    args: {
      start: number;
      end: number;
      appId?: string | null;
      projectId?: number | null;
      limit: number;
    };
    result: ActivityRecord[];
  };
  get_applications: { args: NoArgs; result: ApplicationRecord[] };
  get_file_events: {
    args: { start: number; end: number; projectId?: number | null; limit: number };
    result: FileEventRecord[];
  };

  // Privacy
  get_privacy_rules: { args: NoArgs; result: ProductRule[] };
  list_privacy_rules: { args: NoArgs; result: PrivacyRuleRecord[] };
  approve_folder: { args: NoArgs; result: PrivacyRuleRecord | null };
  exclude_folder: { args: NoArgs; result: PrivacyRuleRecord | null };
  set_folder_enabled: { args: { id: number; enabled: boolean }; result: PrivacyRuleRecord };
  add_exclusion: {
    args: { kind: "exclude_app" | "exclude_title"; value: string };
    result: PrivacyRuleRecord;
  };
  remove_privacy_rule: { args: { id: number }; result: null };

  // Projects
  list_projects: { args: NoArgs; result: ProjectRecord[] };
  register_project: { args: { name?: string | null }; result: ProjectRecord | null };
  remove_project: { args: { id: number }; result: null };
  get_git_events: {
    args: { projectId?: number | null; limit: number };
    result: GitEventRecord[];
  };

  // Timeline (Phase 2)
  query_activities: {
    args: {
      filter: ActivityQuery;
      order: "oldest" | "newest";
      after?: ActivityCursor | null;
      limit: number;
    };
    result: ActivityPage;
  };
  get_activity_buckets: {
    args: { boundaries: number[]; filter: ActivityQuery };
    result: ActivityBucket[];
  };
  get_sessions: { args: { start: number; end: number }; result: SessionSummary[] };
  get_activity_detail: { args: { id: number }; result: ActivityDetail };
  get_browser_events: {
    args: { start: number; end: number; limit: number };
    result: BrowserEventRecord[];
  };
  get_analytics: {
    args: { dayEdges: number[]; filter: ActivityQuery };
    result: AnalyticsReport;
  };
  get_knowledge_graph: {
    args: { query: KnowledgeGraphQuery };
    result: KnowledgeGraph;
  };

  // Screenshots (user-initiated only)
  take_screenshot: { args: NoArgs; result: ScreenshotRecord };
  list_screenshots: {
    args: { beforeCapturedAt?: number | null; beforeId?: number | null; limit: number };
    result: ScreenshotRecord[];
  };
  get_screenshot_image: { args: { id: number }; result: ArrayBuffer };
  delete_screenshot: { args: { id: number }; result: null };

  // Browser integration
  get_browser_status: { args: NoArgs; result: BrowserStatus };
  set_browser_integration: { args: { enabled: boolean }; result: BrowserStatus };
  set_browser_paused: { args: { paused: boolean }; result: BrowserStatus };

  // Data deletion (permanent)
  delete_activity_range: { args: { start: number; end: number }; result: DeletionReport };
  delete_all_activity: { args: { confirmation: string }; result: DeletionReport };

  // Search (Phase 2)
  search_activity: {
    args: { text: string; sources: EventSource[]; limit: number };
    result: ActivityEvent[];
  };

  // Local AI (Ollama on this computer only)
  get_ai_status: { args: NoArgs; result: AiStatus };
  set_ai_settings: { args: { settings: AiSettings }; result: AiStatus };
  rebuild_ai_index: { args: NoArgs; result: AiStatus };
  search_hybrid: { args: { query: HybridQuery }; result: HybridResult };
  summarize_activity: { args: { request: SummaryRequest }; result: GroundedReply };
  ask_memory: { args: { request: MemoryRequest }; result: GroundedReply };

  // Maintenance (Phase 4)
  get_retention_status: { args: NoArgs; result: RetentionStatus };
  preview_retention: { args: { keepDays: number }; result: RetentionPreview };
  set_retention: { args: { settings: RetentionSettings }; result: RetentionStatus };
  check_database: { args: NoArgs; result: IntegrityReport };
  /** Opens the native save dialog; `null` if cancelled. */
  backup_database: { args: NoArgs; result: BackupReport | null };
  open_folder: { args: { which: "data" | "logs" }; result: null };
}

export type CommandName = keyof CommandMap;

/** Runtime list of commands; the type below fails to compile if it drifts from `CommandMap`. */
export const COMMAND_NAMES = [
  "get_app_info",
  "get_subsystem_status",
  "get_database_info",
  "get_capture_status",
  "start_capture",
  "pause_capture",
  "resume_capture",
  "stop_capture",
  "get_capture_settings",
  "update_capture_settings",
  "get_recent_activities",
  "get_activities",
  "get_applications",
  "get_file_events",
  "get_privacy_rules",
  "list_privacy_rules",
  "approve_folder",
  "exclude_folder",
  "set_folder_enabled",
  "add_exclusion",
  "remove_privacy_rule",
  "list_projects",
  "register_project",
  "remove_project",
  "get_git_events",
  "delete_activity_range",
  "delete_all_activity",
  "query_activities",
  "get_activity_buckets",
  "get_sessions",
  "get_activity_detail",
  "get_browser_events",
  "get_analytics",
  "get_knowledge_graph",
  "take_screenshot",
  "list_screenshots",
  "get_screenshot_image",
  "delete_screenshot",
  "get_browser_status",
  "set_browser_integration",
  "set_browser_paused",
  "search_activity",
  "get_ai_status",
  "set_ai_settings",
  "rebuild_ai_index",
  "search_hybrid",
  "summarize_activity",
  "ask_memory",
  "get_retention_status",
  "preview_retention",
  "set_retention",
  "check_database",
  "backup_database",
  "open_folder",
] as const satisfies readonly CommandName[];

type Missing = Exclude<CommandName, (typeof COMMAND_NAMES)[number]>;
/** Compile-time check: every `CommandMap` key is listed in `COMMAND_NAMES`. */
export const COMMAND_LIST_COMPLETE: Missing extends never ? true : Missing = true;

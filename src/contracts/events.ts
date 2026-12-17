/**
 * Activity-event contract, schema version 2.
 *
 * TypeScript mirror of `crates/core/src/event.rs`. Both sides are pinned to
 * `contracts/fixtures/activity_event.v2.json` by tests; change them together.
 */

export const EVENT_SCHEMA_VERSION = 2 as const;

/** UTC milliseconds since the Unix epoch. */
export type Timestamp = number;

export const EVENT_SOURCES = [
  "window",
  "file_system",
  "screenshot",
  "git",
  "browser",
  "system",
] as const;
export type EventSource = (typeof EVENT_SOURCES)[number];

export type FileChangeKind = "created" | "modified" | "deleted" | "renamed";
export type CaptureState = "running" | "paused" | "stopped";

export type EventPayload =
  | {
      type: "app_focused";
      data: { app_id: string; app_name: string; exe_path?: string; title: string };
    }
  | { type: "window_title_changed"; data: { app_id: string; title: string } }
  | { type: "app_started"; data: { app_id: string; app_name: string } }
  | { type: "app_closed"; data: { app_id: string } }
  | {
      type: "file_changed";
      data: { path: string; change: FileChangeKind; previous_path?: string };
    }
  | { type: "screenshot_captured"; data: { screenshot_id: string } }
  | {
      type: "git_commit";
      data: {
        repository: string;
        branch?: string;
        commit: string;
        committed_at: Timestamp;
        summary: string;
      };
    }
  | { type: "git_branch_changed"; data: { repository: string; branch: string } }
  | { type: "browser_visit"; data: { url: string; title: string } }
  | { type: "capture_state_changed"; data: { state: CaptureState } }
  | { type: "idle_state_changed"; data: { idle: boolean } };

export type EventType = EventPayload["type"];

export interface ActivityEvent {
  schema_version: typeof EVENT_SCHEMA_VERSION;
  id: string;
  occurred_at: Timestamp;
  source: EventSource;
  payload: EventPayload;
}

/** The collector allowed to emit each payload type (mirrors `EventPayload::source`). */
export const SOURCE_FOR_TYPE: Readonly<Record<EventType, EventSource>> = {
  app_focused: "window",
  window_title_changed: "window",
  app_started: "window",
  app_closed: "window",
  file_changed: "file_system",
  screenshot_captured: "screenshot",
  git_commit: "git",
  git_branch_changed: "git",
  browser_visit: "browser",
  capture_state_changed: "system",
  idle_state_changed: "system",
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Structural check for data received over IPC. Mirrors
 * `ActivityEvent::is_consistent` and verifies the outer shape.
 */
export function isActivityEvent(value: unknown): value is ActivityEvent {
  if (!isRecord(value) || !isRecord(value.payload)) return false;
  const { schema_version, id, occurred_at, source, payload } = value;
  const type = payload.type;
  return (
    schema_version === EVENT_SCHEMA_VERSION &&
    typeof id === "string" &&
    id.length > 0 &&
    typeof occurred_at === "number" &&
    Number.isInteger(occurred_at) &&
    typeof type === "string" &&
    type in SOURCE_FOR_TYPE &&
    SOURCE_FOR_TYPE[type as EventType] === source &&
    isRecord(payload.data)
  );
}

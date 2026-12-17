/**
 * Groups a chronological list of stored activities into sessions with the
 * gaps between them. Gaps are only shown where the data supports them:
 *
 * - inside a session, after an activity that ended because the user went
 *   idle ("Idle"), or where no window was recorded for a while (for example
 *   an excluded window or a pause) ("Not recorded");
 * - between sessions, as the time with no recording at all.
 */

import type { ActivityRecord, SessionSummary } from "../contracts/records";

/** Shorter gaps are not worth a row. */
export const MIN_GAP_MS = 60_000;

export type GapReason = "idle" | "paused" | "excluded" | "not_recorded";

export type TimelineItem =
  | { kind: "activity"; activity: ActivityRecord }
  | { kind: "gap"; start: number; end: number; reason: GapReason };

export interface SessionGroup {
  sessionId: number;
  session: SessionSummary | null;
  start: number;
  end: number;
  items: TimelineItem[];
}

export interface Section {
  kind: "session" | "between";
  group?: SessionGroup;
  start: number;
  end: number;
}

function gapReason(previous: ActivityRecord): GapReason {
  switch (previous.end_reason) {
    case "idle":
      return "idle";
    case "paused":
      return "paused";
    case "excluded":
      return "excluded";
    default:
      return "not_recorded";
  }
}

/** Activities must be oldest first. */
export function groupSessions(
  activities: readonly ActivityRecord[],
  sessions: readonly SessionSummary[],
  now: number,
): Section[] {
  const byId = new Map(sessions.map((s) => [s.id, s]));
  const groups: SessionGroup[] = [];
  for (const a of activities) {
    const end = a.ended_at ?? now;
    let group = groups[groups.length - 1];
    if (group?.sessionId !== a.session_id) {
      group = {
        sessionId: a.session_id,
        session: byId.get(a.session_id) ?? null,
        start: a.started_at,
        end,
        items: [],
      };
      groups.push(group);
    } else {
      const previous = group.items[group.items.length - 1];
      if (previous?.kind === "activity") {
        const prevEnd = previous.activity.ended_at ?? now;
        if (a.started_at - prevEnd >= MIN_GAP_MS) {
          group.items.push({
            kind: "gap",
            start: prevEnd,
            end: a.started_at,
            reason: gapReason(previous.activity),
          });
        }
      }
    }
    group.items.push({ kind: "activity", activity: a });
    group.end = Math.max(group.end, end);
  }

  const sections: Section[] = [];
  for (const group of groups) {
    const previous = sections[sections.length - 1];
    if (previous?.group && group.start - previous.end >= MIN_GAP_MS) {
      sections.push({ kind: "between", start: previous.end, end: group.start });
    }
    sections.push({ kind: "session", group, start: group.start, end: group.end });
  }
  return sections;
}

export function gapLabel(reason: GapReason): string {
  switch (reason) {
    case "idle":
      return "Idle";
    case "paused":
      return "Recording paused";
    case "excluded":
      return "Excluded window";
    case "not_recorded":
      return "No activity recorded";
  }
}

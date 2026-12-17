import type { ActivityQuery } from "../../contracts/records";

/** Filters chosen in the filter bar (the date range is separate). */
export interface TimelineFilter {
  text: string;
  appId: string | null;
  projectId: number | null;
  sessionId: number | null;
}

export const NO_FILTER: TimelineFilter = {
  text: "",
  appId: null,
  projectId: null,
  sessionId: null,
};

export function isFiltered(f: TimelineFilter): boolean {
  return f.text.trim() !== "" || f.appId !== null || f.projectId !== null || f.sessionId !== null;
}

export function toQuery(
  f: TimelineFilter,
  start: number | null,
  end: number | null,
): ActivityQuery {
  return {
    start,
    end,
    app_id: f.appId,
    project_id: f.projectId,
    session_id: f.sessionId,
    text: f.text.trim() === "" ? null : f.text.trim(),
  };
}

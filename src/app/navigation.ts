import type { Reference } from "../contracts/records";
import { startOfDay } from "../lib/date";
import type { ViewMode } from "../lib/ranges";
import { NO_FILTER, type TimelineFilter } from "../views/timeline/filters";

/** Where to open the timeline (from Analytics, Memory or Search). */
export interface TimelineTarget {
  date: Date;
  mode: ViewMode;
  filter: TimelineFilter;
  /** Activity to select in the day view. */
  activityId?: number | null;
  /** Changes on every request so the timeline re-opens even at the same place. */
  nonce: number;
}

/** Open the day of a record a summary or answer is based on, selecting it. */
export function openReference(open: (t: Omit<TimelineTarget, "nonce">) => void, r: Reference) {
  open({
    date: startOfDay(new Date(r.open_at)),
    mode: "day",
    filter: NO_FILTER,
    activityId: r.activity_id,
  });
}

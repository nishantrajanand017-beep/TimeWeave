/**
 * Local-time ranges for the timeline's day, week and month views.
 * Weeks start on Monday. All edges are local midnights (or local hours),
 * so days with a daylight-saving change are 23 or 25 hours long.
 */

import { addDays, startOfDay } from "./date";

export type ViewMode = "day" | "week" | "month";

export interface TimeRange {
  start: Date;
  /** Exclusive. */
  end: Date;
}

export function startOfWeek(date: Date): Date {
  const day = startOfDay(date);
  const offset = (day.getDay() + 6) % 7; // Monday = 0
  return addDays(day, -offset);
}

export function startOfMonth(date: Date): Date {
  return new Date(date.getFullYear(), date.getMonth(), 1);
}

export function rangeFor(mode: ViewMode, anchor: Date): TimeRange {
  switch (mode) {
    case "day": {
      const start = startOfDay(anchor);
      return { start, end: addDays(start, 1) };
    }
    case "week": {
      const start = startOfWeek(anchor);
      return { start, end: addDays(start, 7) };
    }
    case "month": {
      const start = startOfMonth(anchor);
      return { start, end: new Date(start.getFullYear(), start.getMonth() + 1, 1) };
    }
  }
}

/** The anchor moved one period back (-1) or forward (+1). */
export function step(mode: ViewMode, anchor: Date, direction: -1 | 1): Date {
  switch (mode) {
    case "day":
      return addDays(startOfDay(anchor), direction);
    case "week":
      return addDays(startOfWeek(anchor), 7 * direction);
    case "month": {
      const m = startOfMonth(anchor);
      return new Date(m.getFullYear(), m.getMonth() + direction, 1);
    }
  }
}

/** Whether `range` contains the current moment. */
export function containsNow(range: TimeRange, now: Date): boolean {
  return now >= range.start && now < range.end;
}

/** Local midnights from `start` to `end` inclusive (n + 1 edges for n days). */
export function dayEdges(range: TimeRange): Date[] {
  const edges: Date[] = [];
  for (let d = startOfDay(range.start); d <= range.end; d = addDays(d, 1)) {
    edges.push(d);
  }
  return edges;
}

/** Local hour edges for each day of `range` (24 or 23/25 per day). */
export function hourEdges(range: TimeRange): Date[] {
  const edges: Date[] = [];
  const days = dayEdges(range);
  for (let i = 0; i + 1 < days.length; i++) {
    const day = days[i];
    const next = days[i + 1];
    if (!day || !next) continue;
    for (let h = 0; h < 24; h++) {
      const t = new Date(day.getFullYear(), day.getMonth(), day.getDate(), h);
      if (t < next && (edges.length === 0 || t > (edges[edges.length - 1] ?? t))) edges.push(t);
    }
  }
  edges.push(range.end);
  return edges;
}

/** Monday-first weeks covering the month of `anchor`, as rows of 7 days. */
export function monthGrid(anchor: Date): Date[][] {
  const first = startOfMonth(anchor);
  const start = startOfWeek(first);
  const next = new Date(first.getFullYear(), first.getMonth() + 1, 1);
  const rows: Date[][] = [];
  for (let d = start; d < next;) {
    const row: Date[] = [];
    for (let i = 0; i < 7; i++) {
      row.push(d);
      d = addDays(d, 1);
    }
    rows.push(row);
  }
  return rows;
}

export function formatRangeLabel(mode: ViewMode, range: TimeRange, locale?: string): string {
  switch (mode) {
    case "day":
      return range.start.toLocaleDateString(locale, {
        weekday: "long",
        year: "numeric",
        month: "long",
        day: "numeric",
      });
    case "week": {
      const last = addDays(range.end, -1);
      const from = range.start.toLocaleDateString(locale, { month: "short", day: "numeric" });
      const to = last.toLocaleDateString(locale, {
        month: "short",
        day: "numeric",
        year: "numeric",
      });
      return `${from} – ${to}`;
    }
    case "month":
      return range.start.toLocaleDateString(locale, { month: "long", year: "numeric" });
  }
}

/** `YYYY-MM-DD` for `<input type="date">` (local). */
export function toInputDate(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${String(d.getFullYear())}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** Local midnight of a `YYYY-MM-DD` value, or null. */
export function fromInputDate(value: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!m) return null;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  return Number.isNaN(d.getTime()) ? null : d;
}

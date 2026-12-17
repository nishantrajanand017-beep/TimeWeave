/**
 * Frontend helpers for the Analytics view. The backend measures time per
 * local day and hour; these only group those numbers for display.
 */

import type { DayUsage } from "../contracts/records";
import { addDays, startOfDay } from "./date";
import { dayEdges, startOfMonth, startOfWeek, type TimeRange } from "./ranges";

export type PresetId = "7d" | "30d" | "month" | "12w" | "12m" | "custom";
export type Grouping = "day" | "week" | "month";

export const PRESETS: { id: Exclude<PresetId, "custom">; label: string }[] = [
  { id: "7d", label: "Last 7 days" },
  { id: "30d", label: "Last 30 days" },
  { id: "month", label: "This month" },
  { id: "12w", label: "Last 12 weeks" },
  { id: "12m", label: "Last 12 months" },
];

/** Range for a preset; it always ends at the end of today. */
export function presetRange(id: Exclude<PresetId, "custom">, now: Date): TimeRange {
  const end = addDays(startOfDay(now), 1);
  switch (id) {
    case "7d":
      return { start: addDays(end, -7), end };
    case "30d":
      return { start: addDays(end, -30), end };
    case "month":
      return { start: startOfMonth(now), end };
    case "12w":
      return { start: addDays(startOfWeek(now), -77), end };
    case "12m": {
      const m = startOfMonth(now);
      return { start: new Date(m.getFullYear(), m.getMonth() - 11, 1), end };
    }
  }
}

/** The equally long period just before `range` (for comparisons). */
export function previousRange(range: TimeRange): TimeRange {
  const days = dayEdges(range).length - 1;
  return { start: addDays(range.start, -days), end: range.start };
}

export function defaultGrouping(range: TimeRange): Grouping {
  const days = dayEdges(range).length - 1;
  if (days <= 31) return "day";
  if (days <= 120) return "week";
  return "month";
}

export interface UsageGroup {
  start: Date;
  /** Exclusive. */
  end: Date;
  activeMs: number;
}

/** Sum days into days, Monday-first weeks or calendar months. */
export function groupDays(days: readonly DayUsage[], grouping: Grouping): UsageGroup[] {
  const groups: UsageGroup[] = [];
  for (const d of days) {
    const start = new Date(d.start);
    const key =
      grouping === "day" ? start : grouping === "week" ? startOfWeek(start) : startOfMonth(start);
    const last = groups[groups.length - 1];
    if (last?.start.getTime() === key.getTime()) {
      last.activeMs += d.active_ms;
      last.end = new Date(d.end);
    } else {
      groups.push({ start: key, end: new Date(d.end), activeMs: d.active_ms });
    }
  }
  return groups;
}

/** Monday = 0 … Sunday = 6. */
export function weekdayIndex(d: Date): number {
  return (d.getDay() + 6) % 7;
}

export interface HeatCell {
  weekday: number;
  hour: number;
  activeMs: number;
  /** How many days of this weekday are in the range. */
  days: number;
  /** Most recent day in the range with time in this cell, if any. */
  latestDay: Date | null;
}

/** 7 × 24 cells: active time per weekday and hour, summed over the range. */
export function heatmap(days: readonly DayUsage[]): HeatCell[][] {
  const grid: HeatCell[][] = Array.from({ length: 7 }, (_, weekday) =>
    Array.from({ length: 24 }, (_, hour) => ({
      weekday,
      hour,
      activeMs: 0,
      days: 0,
      latestDay: null,
    })),
  );
  for (const d of days) {
    const date = new Date(d.start);
    const row = grid[weekdayIndex(date)];
    if (!row) continue;
    for (const cell of row) cell.days += 1;
    d.hours.forEach((ms, hour) => {
      const cell = row[hour];
      if (!cell || ms <= 0) return;
      cell.activeMs += ms;
      if (!cell.latestDay || cell.latestDay < date) cell.latestDay = date;
    });
  }
  return grid;
}

/** Percent change, or null when there is nothing to compare with. */
export function percentChange(current: number, previous: number): number | null {
  if (previous <= 0) return null;
  return Math.round(((current - previous) / previous) * 100);
}

/** Share of `part` in `whole`, as a whole percentage. */
export function share(part: number, whole: number): number {
  return whole > 0 ? Math.round((part / whole) * 100) : 0;
}

export function groupLabel(g: UsageGroup, grouping: Grouping, locale?: string): string {
  switch (grouping) {
    case "day":
      return g.start.toLocaleDateString(locale, { month: "short", day: "numeric" });
    case "week":
      return `Week of ${g.start.toLocaleDateString(locale, { month: "short", day: "numeric" })}`;
    case "month":
      return g.start.toLocaleDateString(locale, { month: "short", year: "numeric" });
  }
}

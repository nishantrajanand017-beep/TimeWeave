import { describe, expect, it } from "vitest";
import type { DayUsage } from "../contracts/records";
import {
  defaultGrouping,
  groupDays,
  heatmap,
  percentChange,
  presetRange,
  previousRange,
  share,
} from "./analytics";

const d = (y: number, m: number, day: number) => new Date(y, m - 1, day);
const HOUR = 3_600_000;

function day(date: Date, hours: Record<number, number> = {}): DayUsage {
  const h = Array.from({ length: 24 }, (_, i) => hours[i] ?? 0);
  const end = new Date(date.getFullYear(), date.getMonth(), date.getDate() + 1);
  return {
    start: date.getTime(),
    end: end.getTime(),
    active_ms: h.reduce((a, b) => a + b, 0),
    hours: h,
  };
}

describe("analytics helpers", () => {
  it("builds preset ranges ending today", () => {
    const now = new Date(2026, 11, 17, 15);
    expect(presetRange("7d", now)).toEqual({ start: d(2026, 12, 11), end: d(2026, 12, 18) });
    expect(presetRange("month", now).start).toEqual(d(2026, 12, 1));
    expect(presetRange("12m", now).start).toEqual(d(2026, 1, 1));
    expect(presetRange("12w", now).start).toEqual(d(2026, 9, 28)); // Monday, 12 weeks incl. this one
  });

  it("compares with the period just before", () => {
    expect(previousRange({ start: d(2026, 12, 11), end: d(2026, 12, 18) })).toEqual({
      start: d(2026, 12, 4),
      end: d(2026, 12, 11),
    });
  });

  it("picks a grouping by range length", () => {
    expect(defaultGrouping({ start: d(2026, 12, 1), end: d(2026, 12, 31) })).toBe("day");
    expect(defaultGrouping({ start: d(2026, 9, 28), end: d(2026, 12, 18) })).toBe("week");
    expect(defaultGrouping({ start: d(2026, 1, 1), end: d(2026, 12, 18) })).toBe("month");
  });

  it("groups days into weeks and months across boundaries", () => {
    const days = [d(2026, 11, 29), d(2026, 11, 30), d(2026, 12, 1), d(2026, 12, 7)].map((x) =>
      day(x, { 9: HOUR }),
    );
    const weeks = groupDays(days, "week");
    expect(weeks.map((w) => [w.start, w.activeMs])).toEqual([
      [d(2026, 11, 23), HOUR],
      [d(2026, 11, 30), 2 * HOUR],
      [d(2026, 12, 7), HOUR],
    ]);
    const months = groupDays(days, "month");
    expect(months.map((m) => m.activeMs)).toEqual([2 * HOUR, 2 * HOUR]);
    expect(groupDays(days, "day")).toHaveLength(4);
  });

  it("sums the heatmap by weekday and hour", () => {
    // Two Thursdays and a Friday.
    const days = [
      day(d(2026, 12, 10), { 14: HOUR }),
      day(d(2026, 12, 11)),
      day(d(2026, 12, 17), { 14: 30 * 60_000 }),
    ];
    const grid = heatmap(days);
    const thu = grid[3]?.[14];
    expect(thu?.activeMs).toBe(HOUR + 30 * 60_000);
    expect(thu?.days).toBe(2);
    expect(thu?.latestDay).toEqual(d(2026, 12, 17));
    expect(grid[4]?.[14]?.activeMs).toBe(0);
    expect(grid[4]?.[14]?.days).toBe(1);
  });

  it("computes changes and shares without dividing by zero", () => {
    expect(percentChange(150, 100)).toBe(50);
    expect(percentChange(5, 0)).toBeNull();
    expect(share(1, 3)).toBe(33);
    expect(share(1, 0)).toBe(0);
  });
});

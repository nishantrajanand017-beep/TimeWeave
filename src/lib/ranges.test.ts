import { describe, expect, it } from "vitest";
import {
  containsNow,
  dayEdges,
  formatRangeLabel,
  fromInputDate,
  hourEdges,
  monthGrid,
  rangeFor,
  startOfWeek,
  step,
  toInputDate,
} from "./ranges";

const d = (y: number, m: number, day: number, h = 0) => new Date(y, m - 1, day, h);

describe("timeline ranges", () => {
  it("weeks start on Monday", () => {
    expect(startOfWeek(d(2026, 12, 17, 15))).toEqual(d(2026, 12, 14)); // Thursday → Monday
    expect(startOfWeek(d(2026, 12, 20))).toEqual(d(2026, 12, 14)); // Sunday
    expect(startOfWeek(d(2026, 12, 14))).toEqual(d(2026, 12, 14));
  });

  it("computes day, week and month ranges", () => {
    expect(rangeFor("day", d(2026, 12, 17, 9))).toEqual({
      start: d(2026, 12, 17),
      end: d(2026, 12, 18),
    });
    expect(rangeFor("week", d(2026, 12, 17))).toEqual({
      start: d(2026, 12, 14),
      end: d(2026, 12, 21),
    });
    expect(rangeFor("month", d(2026, 12, 17))).toEqual({
      start: d(2026, 12, 1),
      end: d(2027, 1, 1),
    });
    expect(rangeFor("month", d(2027, 2, 10)).end).toEqual(d(2027, 3, 1));
  });

  it("steps backwards and forwards across month and year ends", () => {
    expect(step("day", d(2026, 12, 31), 1)).toEqual(d(2027, 1, 1));
    expect(step("week", d(2026, 12, 17), -1)).toEqual(d(2026, 12, 7));
    expect(step("month", d(2026, 12, 17), 1)).toEqual(d(2027, 1, 1));
    expect(step("month", d(2027, 1, 31), -1)).toEqual(d(2026, 12, 1));
  });

  it("builds bucket edges", () => {
    const week = rangeFor("week", d(2026, 12, 17));
    const days = dayEdges(week);
    expect(days).toHaveLength(8);
    expect(days[7]).toEqual(week.end);
    const hours = hourEdges(rangeFor("day", d(2026, 12, 17)));
    expect(hours).toHaveLength(25);
    expect(hours[1]).toEqual(d(2026, 12, 17, 1));
    const weekHours = hourEdges(week);
    expect(weekHours.length).toBeGreaterThanOrEqual(7 * 23 + 1);
    expect(weekHours.every((t, i) => i === 0 || t > (weekHours[i - 1] ?? t))).toBe(true);
  });

  it("lays out a Monday-first month grid", () => {
    const grid = monthGrid(d(2026, 12, 17));
    expect(grid[0]?.[0]).toEqual(d(2026, 11, 30));
    expect(grid.flat()).toContainEqual(d(2026, 12, 31));
    expect(grid.every((row) => row.length === 7)).toBe(true);
  });

  it("formats labels and parses date inputs", () => {
    expect(formatRangeLabel("month", rangeFor("month", d(2026, 12, 3)), "en-US")).toBe(
      "December 2026",
    );
    expect(formatRangeLabel("week", rangeFor("week", d(2026, 12, 17)), "en-US")).toBe(
      "Dec 14 – Dec 20, 2026",
    );
    expect(toInputDate(d(2026, 1, 5))).toBe("2026-01-05");
    expect(fromInputDate("2026-01-05")).toEqual(d(2026, 1, 5));
    expect(fromInputDate("garbage")).toBeNull();
    expect(containsNow(rangeFor("day", d(2026, 12, 17)), d(2026, 12, 17, 12))).toBe(true);
  });
});

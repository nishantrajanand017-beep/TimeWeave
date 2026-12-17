import { describe, expect, it } from "vitest";
import { addDays, dayFraction, formatHour, isSameDay, startOfDay } from "./date";

describe("date helpers", () => {
  it("startOfDay zeroes the local time", () => {
    const d = startOfDay(new Date(2026, 4, 3, 15, 30));
    expect([d.getHours(), d.getMinutes(), d.getDate()]).toEqual([0, 0, 3]);
  });

  it("addDays crosses month boundaries", () => {
    expect(addDays(new Date(2026, 0, 31), 1).getMonth()).toBe(1);
  });

  it("isSameDay ignores time", () => {
    expect(isSameDay(new Date(2026, 1, 1, 1), new Date(2026, 1, 1, 23))).toBe(true);
    expect(isSameDay(new Date(2026, 1, 1), new Date(2026, 1, 2))).toBe(false);
  });

  it("dayFraction is clamped", () => {
    const day = new Date(2026, 1, 1);
    expect(dayFraction(day, new Date(2026, 1, 1, 12))).toBeCloseTo(0.5);
    expect(dayFraction(day, new Date(2026, 0, 30))).toBe(0);
    expect(dayFraction(day, new Date(2026, 1, 5))).toBe(1);
  });

  it("formats hours", () => {
    expect(formatHour(7)).toBe("07:00");
  });
});

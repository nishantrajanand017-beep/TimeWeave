import { describe, expect, it } from "vitest";
import { memoryRange, rangeFromQuestion, utcOffsetMinutes } from "./memoryRange";

// Thursday 17 December 2026, 15:30 local time.
const NOW = new Date(2026, 11, 17, 15, 30);
const day = (y: number, m: number, d: number) => new Date(y, m, d).getTime();

describe("memory ranges", () => {
  it("covers whole local days", () => {
    const r = memoryRange("7d", NOW);
    expect(r.start.getTime()).toBe(day(2026, 11, 11));
    expect(r.end.getTime()).toBe(day(2026, 11, 18));
    expect(memoryRange("yesterday", NOW).end.getTime()).toBe(day(2026, 11, 17));
    const ninety = memoryRange("90d", NOW);
    expect((ninety.end.getTime() - ninety.start.getTime()) / 86_400_000).toBeLessThanOrEqual(92);
  });

  it("recognizes time phrases in questions", () => {
    const r = (q: string) => rangeFromQuestion(q, NOW);
    expect(r("What did I do yesterday?")?.start.getTime()).toBe(day(2026, 11, 16));
    expect(r("what did I work on this morning")?.label).toBe("Today");
    const lastWeek = r("Which sites did I open last week?");
    expect(lastWeek?.start.getTime()).toBe(day(2026, 11, 7));
    expect(lastWeek?.end.getTime()).toBe(day(2026, 11, 14));
    const lastMonth = r("show last month");
    expect(lastMonth?.start.getTime()).toBe(day(2026, 10, 1));
    expect(lastMonth?.end.getTime()).toBe(day(2026, 11, 1));
    const tuesday = r("What was I doing on Tuesday afternoon?");
    expect(tuesday?.start.getTime()).toBe(day(2026, 11, 15));
    expect(tuesday?.label).toBe("Tuesday");
    // Same weekday as today means the previous one.
    expect(r("last thursday")?.start.getTime()).toBe(day(2026, 11, 10));
    expect(r("When did I edit the budget?")).toBeNull();
    expect(r("yesterdays")).toBeNull();
  });

  it("reports the local offset east of UTC", () => {
    expect(utcOffsetMinutes(NOW)).toBe(-NOW.getTimezoneOffset());
  });
});

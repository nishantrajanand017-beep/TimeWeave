import { describe, expect, it } from "vitest";
import fixture from "../../contracts/fixtures/activity_event.v2.json";
import { EVENT_SOURCES, SOURCE_FOR_TYPE, isActivityEvent } from "./events";

describe("activity event contract", () => {
  it("accepts every event in the shared fixture", () => {
    expect(fixture.length).toBeGreaterThan(0);
    for (const event of fixture) {
      expect(isActivityEvent(event), JSON.stringify(event)).toBe(true);
    }
  });

  it("fixture covers every payload type", () => {
    const types = new Set(fixture.map((e) => e.payload.type));
    expect([...types].sort()).toEqual(Object.keys(SOURCE_FOR_TYPE).sort());
  });

  it("maps every payload type to a known source", () => {
    for (const source of Object.values(SOURCE_FOR_TYPE)) {
      expect(EVENT_SOURCES).toContain(source);
    }
  });

  it("rejects a mismatched source", () => {
    const [first] = fixture;
    expect(isActivityEvent({ ...first, source: "git" })).toBe(false);
  });

  it("rejects malformed input", () => {
    expect(isActivityEvent(null)).toBe(false);
    expect(isActivityEvent({})).toBe(false);
    expect(isActivityEvent({ ...fixture[0], schema_version: 1 })).toBe(false);
  });
});

import { describe, expect, it } from "vitest";
import { fixtureActivity } from "../test/fakeBackend";
import { groupSessions } from "./sessions";

const MIN = 60_000;

describe("groupSessions", () => {
  it("groups by session and shows idle and between-session gaps", () => {
    const t = 1_000_000_000;
    const activities = [
      fixtureActivity({
        id: 1,
        session_id: 1,
        started_at: t,
        ended_at: t + 5 * MIN,
        end_reason: "idle",
      }),
      fixtureActivity({
        id: 2,
        session_id: 1,
        started_at: t + 15 * MIN,
        ended_at: t + 20 * MIN,
        end_reason: "switched",
      }),
      fixtureActivity({
        id: 3,
        session_id: 1,
        started_at: t + 20 * MIN + 500,
        ended_at: t + 30 * MIN,
        end_reason: "stopped",
      }),
      fixtureActivity({ id: 4, session_id: 2, started_at: t + 90 * MIN, ended_at: null }),
    ];
    const sessions = [
      {
        id: 1,
        started_at: t,
        ended_at: t + 30 * MIN,
        end_reason: "stopped",
        activity_count: 3,
        active_ms: 0,
      },
    ];
    const sections = groupSessions(activities, sessions, t + 100 * MIN);
    expect(sections.map((s) => s.kind)).toEqual(["session", "between", "session"]);
    const first = sections[0]?.group;
    expect(first?.session?.end_reason).toBe("stopped");
    expect(first?.items.map((i) => (i.kind === "gap" ? `gap:${i.reason}` : i.activity.id))).toEqual(
      [1, "gap:idle", 2, 3],
    );
    expect(sections[1]).toMatchObject({ start: t + 30 * MIN, end: t + 90 * MIN });
    expect(sections[2]?.group?.session).toBeNull();
    expect(sections[2]?.end).toBe(t + 100 * MIN);
  });

  it("returns nothing for no activities", () => {
    expect(groupSessions([], [], 0)).toEqual([]);
  });
});

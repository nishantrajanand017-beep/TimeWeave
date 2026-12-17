import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../app/App";
import type * as Ipc from "../lib/ipc";
import { startOfDay } from "../lib/date";
import { FakeBackend, fixtureActivity } from "../test/fakeBackend";

let backend = new FakeBackend();

vi.mock("../lib/ipc", async (importOriginal) => {
  const real = await importOriginal<typeof Ipc>();
  return { ...real, call: (command: string, args?: unknown) => backend.handle(command, args) };
});

const MIN = 60_000;

beforeEach(() => {
  backend = new FakeBackend();
});

async function openAnalytics() {
  render(<App />);
  await screen.findByText("Not recording", { selector: ".capture-state" });
  fireEvent.click(screen.getByRole("button", { name: "Analytics" }));
}

function seed() {
  const day = startOfDay(new Date()).getTime();
  backend.activities = [
    fixtureActivity({
      id: 1,
      app_id: "editor.exe",
      app_name: "Fixture Editor",
      started_at: day + 60 * MIN,
      ended_at: day + 100 * MIN,
      end_reason: "switched",
      session_id: 1,
    }),
    fixtureActivity({
      id: 2,
      app_id: "browser.exe",
      app_name: "Fixture Browser",
      started_at: day + 100 * MIN,
      ended_at: day + 110 * MIN,
      end_reason: "stopped",
      session_id: 1,
    }),
  ];
}

describe("analytics", () => {
  it("shows measured totals, applications and comparisons from the backend", async () => {
    seed();
    await openAnalytics();
    const summary = await screen.findByLabelText("Summary");
    expect(within(summary).getByText("50m")).toBeInTheDocument();
    expect(within(summary).getAllByText("no earlier data")).toHaveLength(2);
    expect(
      screen.getByRole("button", { name: /^Fixture Editor: 40m \(80%\)/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /^Fixture Browser: 10m \(20%\)/ }),
    ).toBeInTheDocument();
    const call = backend.calls.find((c) => c.command === "get_analytics");
    expect((call?.args as { dayEdges: number[] }).dayEdges).toHaveLength(8);
    // The session histogram puts the 50-minute session in 30–60 min.
    expect(screen.getByRole("button", { name: /^30 min–1 h: 1 session/ })).toBeEnabled();
  });

  it("opens the timeline filtered to an application when its bar is clicked", async () => {
    seed();
    await openAnalytics();
    fireEvent.click(await screen.findByRole("button", { name: /^Fixture Editor: 40m/ }));
    expect(screen.getByRole("heading", { level: 1, name: "Timeline" })).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByRole("combobox", { name: "Application" })).toHaveValue("editor.exe");
    });
    await waitFor(() => {
      expect(screen.queryByText("Fixture Browser", { selector: "td" })).toBeNull();
    });
  });

  it("opens the day of a heatmap cell and a session-length bar", async () => {
    seed();
    await openAnalytics();
    const weekday = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][
      (new Date().getDay() + 6) % 7
    ];
    const cells = await screen.findAllByRole("gridcell", {
      name: new RegExp(`^${weekday ?? ""} .*: 50m over 1 `),
    });
    expect(cells).toHaveLength(1);
    const cell = cells[0] as HTMLElement;
    expect(cell).toBeEnabled();
    fireEvent.click(cell);
    expect(screen.getByRole("button", { name: "Day" })).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(screen.getByRole("button", { name: "Analytics" }));
    fireEvent.click(await screen.findByRole("button", { name: /^30 min–1 h: 1 session/ }));
    await waitFor(() => {
      expect(screen.getByRole("combobox", { name: "Session" })).toHaveValue("1");
    });
  });

  it("changes range and grouping, validates custom dates and shows empty states", async () => {
    await openAnalytics();
    expect(await screen.findByText("No recorded activity in this range")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Last 12 months" }));
    await waitFor(() => {
      const last = backend.calls.filter((c) => c.command === "get_analytics").at(-2);
      expect((last?.args as { dayEdges: number[] }).dayEdges.length).toBeGreaterThan(300);
    });
    fireEvent.click(screen.getByRole("button", { name: "Custom" }));
    fireEvent.change(screen.getByLabelText("From date"), { target: { value: "2026-03-10" } });
    fireEvent.change(screen.getByLabelText("To date"), { target: { value: "2026-03-01" } });
    expect(await screen.findByText("The end date is before the start date.")).toBeInTheDocument();
  });
});

import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../app/App";
import type * as Ipc from "../lib/ipc";
import { CommandError } from "../lib/ipc";
import { startOfDay } from "../lib/date";
import { FakeBackend, fixtureActivity } from "../test/fakeBackend";

let backend = new FakeBackend();

vi.mock("../lib/ipc", async (importOriginal) => {
  const real = await importOriginal<typeof Ipc>();
  return {
    ...real,
    call: (command: string, args?: unknown) => backend.handle(command, args),
  };
});

const MIN = 60_000;
const HOUR = 60 * MIN;

/** Three activities today in session 7 (with an idle gap) and one in session 8. */
function seedToday() {
  const day = startOfDay(new Date()).getTime();
  backend.activities = [
    fixtureActivity({
      id: 1,
      app_id: "editor.exe",
      app_name: "Fixture Editor",
      title: "Quarterly plan",
      started_at: day + 1 * HOUR,
      ended_at: day + 1 * HOUR + 20 * MIN,
      end_reason: "idle",
      session_id: 7,
      project_id: 3,
      project_name: "Fixture Project",
    }),
    fixtureActivity({
      id: 2,
      app_id: "browser.exe",
      app_name: "Fixture Browser",
      title: "Docs page",
      started_at: day + 1 * HOUR + 40 * MIN,
      ended_at: day + 2 * HOUR,
      end_reason: "switched",
      session_id: 7,
    }),
    fixtureActivity({
      id: 3,
      app_id: "editor.exe",
      app_name: "Fixture Editor",
      title: "Budget notes",
      started_at: day + 2 * HOUR,
      ended_at: day + 2 * HOUR + 30 * MIN,
      end_reason: "stopped",
      session_id: 7,
    }),
    fixtureActivity({
      id: 4,
      app_id: "terminal.exe",
      app_name: "Fixture Terminal",
      title: "build",
      started_at: day + 4 * HOUR,
      ended_at: day + 4 * HOUR + 10 * MIN,
      end_reason: "stopped",
      session_id: 8,
    }),
  ];
  backend.projects = [
    { id: 3, name: "Fixture Project", root_path: "C:/example", git_path: null, created_at: 0 },
  ];
}

beforeEach(() => {
  backend = new FakeBackend();
});

async function renderApp() {
  render(<App />);
  await screen.findByText("Not recording", { selector: ".capture-state" });
}

describe("timeline day view", () => {
  it("renders stored activities grouped by session with gaps", async () => {
    seedToday();
    await renderApp();
    expect(await screen.findByText("Quarterly plan")).toBeInTheDocument();
    expect(screen.getByText(/^Session #7/)).toBeInTheDocument();
    expect(screen.getByText(/^Session #8/)).toBeInTheDocument();
    expect(screen.getByText(/^Idle · 20m/)).toBeInTheDocument();
    expect(screen.getByText(/^No recording · 1h 30m/)).toBeInTheDocument();
    // One colored block per activity on the application lane.
    expect(
      screen.getAllByRole("button", { name: /^Fixture (Editor|Browser|Terminal), / }),
    ).toHaveLength(4);
    expect(backend.calls.some((c) => c.command === "query_activities")).toBe(true);
  });

  it("shows details and moves between activities in the session", async () => {
    seedToday();
    await renderApp();
    fireEvent.click(await screen.findByText("Docs page"));
    const panel = await screen.findByRole("complementary", { name: "Activity details" });
    expect(await within(panel).findByText("activity 2 of 3", { exact: false })).toBeInTheDocument();
    expect(within(panel).getByText("None")).toBeInTheDocument(); // no project
    expect(within(panel).getByText("(path not recorded)")).toBeInTheDocument();
    fireEvent.click(within(panel).getByRole("button", { name: /Next in session/ }));
    expect(await within(panel).findByText("Budget notes")).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: /Next in session/ })).toBeDisabled();
    fireEvent.click(within(panel).getByRole("button", { name: /Previous in session/ }));
    expect(await within(panel).findByText("Docs page")).toBeInTheDocument();
    fireEvent.click(within(panel).getByRole("button", { name: "Close details" }));
    expect(screen.queryByRole("complementary", { name: "Activity details" })).toBeNull();
  });

  it("filters by application, project, session and text using backend queries", async () => {
    seedToday();
    await renderApp();
    await screen.findByText("Quarterly plan");
    const bar = screen.getByRole("search", { name: "Filter activity" });

    fireEvent.change(within(bar).getByRole("combobox", { name: "Application" }), {
      target: { value: "terminal.exe" },
    });
    await waitFor(() => {
      expect(screen.queryByText("Quarterly plan")).toBeNull();
    });
    expect(screen.getByText("build")).toBeInTheDocument();
    const last = backend.calls.filter((c) => c.command === "query_activities").pop();
    expect(last?.args).toMatchObject({ filter: { app_id: "terminal.exe" } });

    fireEvent.click(within(bar).getByRole("button", { name: "Clear" }));
    await screen.findByText("Quarterly plan");
    fireEvent.change(within(bar).getByRole("combobox", { name: "Project" }), {
      target: { value: "3" },
    });
    await waitFor(() => {
      expect(screen.queryByText("Docs page")).toBeNull();
    });
    expect(screen.getByText("Quarterly plan")).toBeInTheDocument();

    fireEvent.click(within(bar).getByRole("button", { name: "Clear" }));
    await screen.findByText("Docs page");
    fireEvent.change(within(bar).getByRole("combobox", { name: "Session" }), {
      target: { value: "8" },
    });
    await waitFor(() => {
      expect(screen.queryByText("Docs page")).toBeNull();
    });
    expect(screen.getByText("build")).toBeInTheDocument();

    fireEvent.click(within(bar).getByRole("button", { name: "Clear" }));
    await screen.findByText("Docs page");
    fireEvent.change(within(bar).getByRole("searchbox"), { target: { value: "budget" } });
    await waitFor(() => {
      expect(screen.queryByText("Docs page")).toBeNull();
    });
    expect(screen.getByText("Budget notes")).toBeInTheDocument();

    fireEvent.change(within(bar).getByRole("searchbox"), {
      target: { value: "nothing-like-this" },
    });
    expect(await screen.findByText("No matching activity")).toBeInTheDocument();
  });

  it("shows backend errors", async () => {
    await renderApp();
    backend.activities = [];
    const original = backend.handle;
    backend.handle = (command, args) =>
      command === "query_activities"
        ? Promise.reject(new CommandError({ code: "storage", message: "Fixture database error" }))
        : original(command, args);
    fireEvent.click(screen.getByRole("button", { name: "Previous day" }));
    expect(await screen.findByText("Fixture database error")).toBeInTheDocument();
  });
});

describe("timeline navigation", () => {
  it("switches between day, week and month and back to today", async () => {
    seedToday();
    await renderApp();
    await screen.findByText("Quarterly plan");

    fireEvent.click(screen.getByRole("button", { name: "Week" }));
    expect(screen.getByRole("button", { name: "Week" })).toHaveAttribute("aria-pressed", "true");
    expect(await screen.findByRole("table", { name: "Week overview" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Next week" })).toBeDisabled();
    // Today's row totals 1h 20m of activity.
    expect(await screen.findByText("1h 20m")).toBeInTheDocument();
    expect(screen.getByText("Sessions")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Previous week" }));
    expect(await screen.findByText("No activity recorded this week")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Next week" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Today" }));
    expect(await screen.findByText("1h 20m")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Month" }));
    const month = await screen.findByRole("table", { name: "Month overview" });
    const today = new Date();
    const cell = await within(month).findByRole("button", {
      name: new RegExp(
        `^${today.toLocaleDateString(undefined, { dateStyle: "full" })}, 1h 20m active`,
      ),
    });
    fireEvent.click(cell);
    expect(screen.getByRole("button", { name: "Day" })).toHaveAttribute("aria-pressed", "true");
    expect(await screen.findByText("Quarterly plan")).toBeInTheDocument();
  });

  it("selects a date with the date input", async () => {
    seedToday();
    await renderApp();
    await screen.findByText("Quarterly plan");
    const input = screen.getByLabelText("Go to date");
    fireEvent.change(input, { target: { value: "2024-02-29" } });
    expect(await screen.findByText(/February 29, 2024|29 February 2024/)).toBeInTheDocument();
    expect(await screen.findByText("No activity recorded for this day")).toBeInTheDocument();
    const calls = backend.calls.filter((c) => c.command === "query_activities");
    expect(calls[calls.length - 1]?.args).toMatchObject({
      filter: { start: new Date(2024, 1, 29).getTime(), end: new Date(2024, 2, 1).getTime() },
    });
    // Future dates are ignored.
    fireEvent.change(input, { target: { value: "2999-01-01" } });
    expect(screen.getByText(/2024/)).toBeInTheDocument();
  });

  it("opens a session from the week list on its day, filtered to it", async () => {
    seedToday();
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Week" }));
    const sessions = await screen.findByText("Sessions");
    const table = sessions.closest(".panel") as HTMLElement;
    const rows = within(table).getAllByRole("row").slice(1);
    expect(rows).toHaveLength(2);
    fireEvent.click(rows[0] as HTMLElement); // newest first: session 8
    expect(await screen.findByText("build")).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.queryByText("Quarterly plan")).toBeNull();
    });
    expect(screen.getByRole("combobox", { name: "Session" })).toHaveValue("8");
  });
});

describe("search", () => {
  it("pages through results from the backend", async () => {
    const day = startOfDay(new Date()).getTime();
    backend.activities = Array.from({ length: 60 }, (_, i) =>
      fixtureActivity({
        id: i + 1,
        title: `Report draft ${String(i + 1)}`,
        started_at: day + i * MIN,
        ended_at: day + i * MIN + 30_000,
      }),
    );
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Search" }));
    fireEvent.change(screen.getByRole("searchbox", { name: "Search activity" }), {
      target: { value: "report" },
    });
    fireEvent.click(within(screen.getByRole("search")).getByRole("button", { name: "Search" }));
    const results = await screen.findByRole("table", { name: "Search results" });
    expect(within(results).getAllByRole("row")).toHaveLength(51);
    expect(within(results).getAllByRole("row")[1]).toHaveTextContent("Report draft 60");
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await waitFor(() => {
      expect(within(results).getAllByRole("row")).toHaveLength(61);
    });
    expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();
    fireEvent.click(within(results).getByText("Report draft 5"));
    expect(
      await screen.findByRole("complementary", { name: "Activity details" }),
    ).toBeInTheDocument();

    fireEvent.change(screen.getByRole("searchbox", { name: "Search activity" }), {
      target: { value: "zzz" },
    });
    fireEvent.submit(screen.getByRole("searchbox", { name: "Search activity" }));
    expect(await screen.findByText("No results")).toBeInTheDocument();
  });
});

describe("screenshots", () => {
  it("takes a screenshot only on click, shows it and deletes it after confirmation", async () => {
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Screenshots" }));
    expect(await screen.findByText("No screenshots")).toBeInTheDocument();
    expect(backend.calls.some((c) => c.command === "take_screenshot")).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "Take screenshot" }));
    expect(await screen.findByText(/Screenshot saved at/)).toBeInTheDocument();
    expect(backend.screenshots).toHaveLength(1);
    expect(await screen.findByText(/not linked to an activity/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    const confirm = screen.getByRole("alertdialog", { name: "Confirm deletion" });
    fireEvent.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(backend.screenshots).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    fireEvent.click(
      within(screen.getByRole("alertdialog")).getByRole("button", { name: "Delete screenshot" }),
    );
    expect(await screen.findByText("No screenshots")).toBeInTheDocument();
    expect(backend.screenshots).toHaveLength(0);
  });

  it("reports capture failures", async () => {
    backend.screenshotError = new CommandError({
      code: "privacy_blocked",
      message: "The window in front is excluded by your privacy settings.",
    });
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Screenshots" }));
    fireEvent.click(await screen.findByRole("button", { name: "Take screenshot" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("excluded by your privacy settings");
    expect(backend.screenshots).toHaveLength(0);
  });
});

describe("browser integration settings", () => {
  it("is off by default and can be turned on, paused, resumed and turned off", async () => {
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    const panel = (await screen.findByText("Browser activity (Chrome)")).closest(
      ".panel",
    ) as HTMLElement;
    expect(await within(panel).findByText(/^Off\./)).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: "Pause" })).toBeDisabled();

    fireEvent.click(within(panel).getByRole("button", { name: "Turn on" }));
    expect(
      await within(panel).findByText(/^On\. Pages are recorded while recording/),
    ).toBeInTheDocument();
    expect(within(panel).getByText("Registered for this user")).toBeInTheDocument();
    fireEvent.click(within(panel).getByRole("button", { name: "Pause" }));
    expect(await within(panel).findByText(/^Paused\./)).toBeInTheDocument();
    fireEvent.click(within(panel).getByRole("button", { name: "Resume" }));
    expect(await within(panel).findByText(/^On\./)).toBeInTheDocument();
    fireEvent.click(within(panel).getByRole("button", { name: "Turn off" }));
    expect(await within(panel).findByText(/^Off\./)).toBeInTheDocument();
    expect(backend.browser).toMatchObject({ enabled: false, paused: false });
  });
});

import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../app/App";
import type { GroundedReply, MemoryRequest } from "../contracts/records";
import { addDays, startOfDay } from "../lib/date";
import type * as Ipc from "../lib/ipc";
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

async function open(view: string) {
  render(<App />);
  await screen.findByText("Not recording", { selector: ".capture-state" });
  fireEvent.click(screen.getByRole("button", { name: view }));
}

/** The form's submit button (the sidebar has a button with the same name). */
function submit(): HTMLElement {
  const main = screen.getByRole("main");
  const button = main.querySelector<HTMLElement>("form button[type=submit]");
  if (!button) throw new Error("no submit button");
  return button;
}

function seed() {
  const yesterday = addDays(startOfDay(new Date()), -1).getTime();
  backend.activities = [
    fixtureActivity({
      id: 7,
      app_id: "sheet.exe",
      app_name: "Fixture Sheets",
      title: "Budget 2026.xlsx",
      started_at: yesterday + 600 * MIN,
      ended_at: yesterday + 640 * MIN,
      end_reason: "switched",
    }),
    fixtureActivity({
      id: 8,
      app_id: "editor.exe",
      app_name: "Fixture Editor",
      title: "Budgeting notes.md",
      started_at: yesterday + 650 * MIN,
      ended_at: yesterday + 660 * MIN,
      end_reason: "stopped",
    }),
  ];
}

function answer(): GroundedReply {
  const a = backend.activities[0];
  if (!a) throw new Error("seed first");
  return {
    label: "Yesterday",
    facts: ["Measured active time: 50m"],
    references: [
      {
        kind: "activity",
        activity_id: a.id,
        open_at: a.started_at,
        started_at: a.started_at,
        ended_at: a.ended_at,
        app_name: a.app_name,
        title: a.title,
        duration_ms: 40 * MIN,
        count: 1,
        line: "",
      },
    ],
    points: [
      { text: "You worked on Budget 2026.xlsx in Fixture Sheets.", sources: [0], supported: true },
      { text: "You also called a colleague.", sources: [], supported: false },
    ],
    not_found: false,
    warnings: ["One statement could not be matched to your records."],
    model: "llama3.2:3b",
    ai_error: null,
    semantic: "used",
    took_ms: 1200,
  };
}

describe("local AI settings", () => {
  it("is off by default and turns on with the installed models", async () => {
    await open("Settings");
    const panel = await screen.findByRole("heading", { name: "Local AI (Ollama)" });
    const section = panel.closest(".panel") as HTMLElement;
    expect(within(section).getByText("Off")).toBeInTheDocument();
    expect(within(section).getByText(/Running \(version 0\.0\.0-fixture\)/)).toBeInTheDocument();
    fireEvent.click(within(section).getByRole("button", { name: "Turn on local AI" }));
    await within(section).findByRole("button", { name: "Turn off local AI" });
    const call = backend.calls.find((c) => c.command === "set_ai_settings");
    expect(call?.args).toMatchObject({ settings: { enabled: true } });
  });

  it("explains how to install models when none are present", async () => {
    backend.ai = { ...backend.ai, models: [] };
    await open("Settings");
    expect(await screen.findByText(/No models are installed/)).toBeInTheDocument();
    expect(screen.getByText("ollama pull nomic-embed-text")).toBeInTheDocument();
  });
});

describe("ask", () => {
  it("asks about the period named in the question and links statements to records", async () => {
    seed();
    backend.ai = { ...backend.ai, settings: { ...backend.ai.settings, enabled: true } };
    backend.nextReply = answer();
    await open("Ask");
    const box = await screen.findByRole("textbox", { name: "Question" });
    fireEvent.change(box, { target: { value: "What did I work on yesterday?" } });
    fireEvent.click(submit());

    expect(await screen.findByText(/You worked on Budget 2026\.xlsx/)).toBeInTheDocument();
    const sent = backend.calls.find((c) => c.command === "ask_memory")?.args as {
      request: MemoryRequest;
    };
    const today = startOfDay(new Date());
    expect(sent.request.filter.start).toBe(addDays(today, -1).getTime());
    expect(sent.request.filter.end).toBe(today.getTime());
    expect(sent.request.label).toBe("Yesterday");
    expect(sent.request.utc_offset_minutes).toBe(-new Date().getTimezoneOffset());
    expect(sent.request.history).toEqual([]);

    // Unsupported statements are marked, warnings and facts shown.
    expect(screen.getByText("not in records")).toBeInTheDocument();
    expect(screen.getByText(/could not be matched/)).toBeInTheDocument();
    expect(screen.getByText("Measured active time: 50m")).toBeInTheDocument();

    // A source opens that activity on the timeline.
    fireEvent.click(screen.getByRole("button", { name: /^Source 1: Fixture Sheets/ }));
    const details = await screen.findByRole("complementary", { name: "Activity details" });
    expect(within(details).getAllByText(/Budget 2026\.xlsx/).length).toBeGreaterThan(0);
  });

  it("sends earlier answers as context and can clear the conversation", async () => {
    seed();
    backend.ai = { ...backend.ai, settings: { ...backend.ai.settings, enabled: true } };
    backend.nextReply = answer();
    await open("Ask");
    const box = await screen.findByRole("textbox", { name: "Question" });
    fireEvent.change(box, { target: { value: "What did I work on yesterday?" } });
    fireEvent.click(submit());
    await screen.findByText(/You worked on Budget/);

    fireEvent.change(box, { target: { value: "For how long?" } });
    fireEvent.click(submit());
    await waitFor(() => {
      expect(backend.calls.filter((c) => c.command === "ask_memory")).toHaveLength(2);
    });
    const second = backend.calls.filter((c) => c.command === "ask_memory")[1]?.args as {
      request: MemoryRequest;
    };
    expect(second.request.history).toHaveLength(1);
    expect(second.request.history[0]?.question).toBe("What did I work on yesterday?");
    expect(second.request.label).toBe("Last 30 days");

    fireEvent.click(await screen.findByRole("button", { name: "Clear conversation" }));
    expect(screen.queryByText(/You worked on Budget/)).not.toBeInTheDocument();
  });

  it("lets the user stop waiting for a stuck model and ask again", async () => {
    seed();
    backend.ai = { ...backend.ai, settings: { ...backend.ai.settings, enabled: true } };
    backend.stuckModel = true;
    await open("Ask");
    const box = await screen.findByRole("textbox", { name: "Question" });
    fireEvent.change(box, { target: { value: "What did I do yesterday?" } });
    fireEvent.click(submit());
    fireEvent.click(await screen.findByRole("button", { name: "Stop waiting" }));
    expect(await screen.findByText(/Stopped waiting for the local model/)).toBeInTheDocument();

    backend.stuckModel = false;
    backend.nextReply = answer();
    fireEvent.change(box, { target: { value: "What did I do yesterday?" } });
    fireEvent.click(submit());
    expect(await screen.findByText(/You worked on Budget 2026\.xlsx/)).toBeInTheDocument();
  });

  it("says when local AI is off", async () => {
    await open("Ask");
    expect(await screen.findByText(/Local AI is off/)).toBeInTheDocument();
  });
});

describe("search by meaning", () => {
  it("labels word and meaning matches", async () => {
    seed();
    backend.ai = { ...backend.ai, settings: { ...backend.ai.settings, enabled: true } };
    await open("Search");
    await screen.findByPlaceholderText(/Words or meaning/);
    fireEvent.change(screen.getByRole("searchbox", { name: "Search activity" }), {
      target: { value: "budget" },
    });
    fireEvent.click(submit());
    const table = await screen.findByRole("table", { name: "Search results" });
    // "budget" matches both titles as words ("Budgeting" contains it).
    expect(within(table).getAllByText("Words")).toHaveLength(2);
    expect(backend.calls.some((c) => c.command === "search_hybrid")).toBe(true);
  });

  it("says when only words are matched", async () => {
    seed();
    await open("Search");
    fireEvent.change(screen.getByRole("searchbox", { name: "Search activity" }), {
      target: { value: "budgets" },
    });
    fireEvent.click(submit());
    expect(await screen.findByText(/Matching words only/)).toBeInTheDocument();
  });

  it("shows meaning-only matches", async () => {
    seed();
    backend.ai = { ...backend.ai, settings: { ...backend.ai.settings, enabled: true } };
    await open("Search");
    await screen.findByPlaceholderText(/Words or meaning/);
    fireEvent.change(screen.getByRole("searchbox", { name: "Search activity" }), {
      target: { value: "budgeting" },
    });
    fireEvent.click(submit());
    const table = await screen.findByRole("table", { name: "Search results" });
    expect(within(table).getByText("Words")).toBeInTheDocument();
    expect(within(table).getByText("Meaning")).toBeInTheDocument();
  });
});

describe("timeline summary", () => {
  it("can stop waiting for a stuck model", async () => {
    seed();
    backend.ai = { ...backend.ai, settings: { ...backend.ai.settings, enabled: true } };
    backend.stuckModel = true;
    await open("Timeline");
    fireEvent.click(screen.getByRole("button", { name: "Summary" }));
    const panel = await screen.findByLabelText("Activity summary");
    fireEvent.click(within(panel).getByRole("button", { name: "Summarize" }));
    fireEvent.click(await within(panel).findByRole("button", { name: "Stop waiting" }));
    expect(await within(panel).findByText(/Stopped waiting/)).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: "Summarize" })).toBeEnabled();
  });

  it("summarizes the shown range on request", async () => {
    seed();
    backend.ai = { ...backend.ai, settings: { ...backend.ai.settings, enabled: true } };
    await open("Timeline");
    fireEvent.click(screen.getByRole("button", { name: "Summary" }));
    const panel = await screen.findByLabelText("Activity summary");
    expect(backend.calls.some((c) => c.command === "summarize_activity")).toBe(false);
    backend.nextReply = { ...answer(), label: "Today" };
    fireEvent.click(within(panel).getByRole("button", { name: "Summarize" }));
    expect(await within(panel).findByText(/You worked on Budget 2026/)).toBeInTheDocument();
    const req = backend.calls.find((c) => c.command === "summarize_activity")?.args as {
      request: { filter: { start: number; end: number } };
    };
    expect(req.request.filter.start).toBe(startOfDay(new Date()).getTime());
    expect(req.request.filter.end).toBe(addDays(startOfDay(new Date()), 1).getTime());
  });
});

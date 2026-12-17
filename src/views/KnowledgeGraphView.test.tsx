import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../app/App";
import { startOfDay } from "../lib/date";
import type * as Ipc from "../lib/ipc";
import { FakeBackend, fixtureActivity } from "../test/fakeBackend";

let backend = new FakeBackend();

vi.mock("../lib/ipc", async (importOriginal) => {
  const real = await importOriginal<typeof Ipc>();
  return {
    ...real,
    call: (command: string, args?: unknown) => backend.handle(command, args),
  };
});

function createMockCanvasContext(): CanvasRenderingContext2D {
  const noop = () => undefined;
  return {
    save: noop,
    restore: noop,
    setTransform: noop,
    fillRect: noop,
    translate: noop,
    scale: noop,
    beginPath: noop,
    closePath: noop,
    moveTo: noop,
    lineTo: noop,
    quadraticCurveTo: noop,
    arc: noop,
    ellipse: noop,
    fill: noop,
    stroke: noop,
    strokeRect: noop,
    fillText: noop,
    measureText: (t: string) => ({ width: t.length * 7 }) as TextMetrics,
    fillStyle: "",
    strokeStyle: "",
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
    font: "",
    textAlign: "left",
    textBaseline: "alphabetic",
    globalAlpha: 1,
  } as unknown as CanvasRenderingContext2D;
}

function seedFixtureGraph(nodeActivities = 8) {
  const day = startOfDay(new Date()).getTime();
  backend.projects = [
    {
      id: 1,
      name: "Fixture Project",
      root_path: "C:/example/project",
      git_path: "C:/example/project",
      created_at: day,
    },
  ];
  backend.rules = [
    {
      id: 1,
      kind: "watch_folder",
      value: "C:/example/project",
      enabled: true,
      created_at: day,
    },
  ];
  backend.activities = Array.from({ length: nodeActivities }, (_, i) =>
    fixtureActivity({
      id: i + 1,
      app_id: i % 2 === 0 ? "code.exe" : "chrome.exe",
      app_name: i % 2 === 0 ? "Fixture Code" : "Fixture Chrome",
      title: `Fixture Task ${String(i + 1)}`,
      started_at: day + i * 60_000,
      ended_at: day + i * 60_000 + 30_000,
      end_reason: "switched",
      session_id: (i % 2) + 1,
      project_id: i % 2 === 0 ? 1 : null,
      project_name: i % 2 === 0 ? "Fixture Project" : null,
    }),
  );
  backend.browserEvents = [
    {
      id: 1,
      occurred_at: day + 70_000,
      kind: "navigation",
      url: "https://www.google.com/search",
      domain: "google.com",
      title: "fixture query - Google Search",
      browser: "chrome",
      session_id: 2,
      activity_id: 2,
    },
    {
      id: 2,
      occurred_at: day + 80_000,
      kind: "navigation",
      url: "https://example.com/docs",
      domain: "example.com",
      title: "Fixture Docs",
      browser: "chrome",
      session_id: 2,
      activity_id: 2,
    },
  ];
  backend.fileEvents = [
    {
      id: 1,
      occurred_at: day + 90_000,
      path: "C:/example/project/notes.txt",
      previous_path: null,
      change: "modified",
      project_id: 1,
      project_name: "Fixture Project",
    },
  ];
}

beforeEach(() => {
  backend = new FakeBackend();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() =>
    createMockCanvasContext(),
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getBoundingClientRect").mockReturnValue({
    left: 0,
    top: 0,
    right: 1000,
    bottom: 650,
    width: 1000,
    height: 650,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  });
  vi.spyOn(HTMLDivElement.prototype, "getBoundingClientRect").mockReturnValue({
    left: 0,
    top: 0,
    right: 1000,
    bottom: 650,
    width: 1000,
    height: 650,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  });
});

async function openKnowledgeGraph() {
  render(<App />);
  await screen.findByText("Not recording", { selector: ".capture-state" });
  fireEvent.click(screen.getByRole("button", { name: "Knowledge Graph" }));
}

describe("KnowledgeGraphView", () => {
  it("shows an empty state when no activity is recorded", async () => {
    await openKnowledgeGraph();
    expect(await screen.findByText("No recorded activity yet")).toBeInTheDocument();
  });

  it("renders nodes, zoom controls, wheel zoom, panning, fit and reset layout", async () => {
    seedFixtureGraph();
    await openKnowledgeGraph();

    const canvas = await screen.findByLabelText("Knowledge Graph network canvas");
    expect(canvas).toBeInTheDocument();

    const zoomReadout = screen.getByLabelText(/^Zoom \d+%$/);
    const parseZoom = () => Number(zoomReadout.textContent.replace("%", ""));
    // Wait for initial fitToScreen calculation to update the readout.
    await waitFor(() => {
      expect(parseZoom()).not.toBe(100);
    });
    const initialZoom = parseZoom();
    expect(initialZoom).toBeGreaterThanOrEqual(15);

    // Zoom in button increases zoom percentage.
    fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
    await waitFor(() => {
      expect(parseZoom()).toBeGreaterThan(initialZoom);
    });
    const afterZoomIn = parseZoom();

    // Zoom out button decreases zoom percentage.
    fireEvent.click(screen.getByRole("button", { name: "Zoom out" }));
    await waitFor(() => {
      expect(parseZoom()).toBeLessThan(afterZoomIn);
    });

    // Mouse-wheel zoom up increases zoom percentage.
    const beforeWheel = parseZoom();
    fireEvent(
      canvas,
      new WheelEvent("wheel", { deltaY: -120, clientX: 500, clientY: 325, bubbles: true }),
    );
    await waitFor(() => {
      expect(parseZoom()).toBeGreaterThan(beforeWheel);
    });

    // Fit & Reset layout controls work without errors.
    fireEvent.click(screen.getByRole("button", { name: "Fit" }));
    fireEvent.click(screen.getByRole("button", { name: "Reset layout" }));

    // Drag-panning across the canvas updates virtual scrollbars cleanly.
    fireEvent.mouseDown(canvas, { button: 0, clientX: 400, clientY: 300 });
    fireEvent.mouseMove(canvas, { clientX: 520, clientY: 380 });
    fireEvent.mouseUp(canvas);
    expect(screen.getByRole("scrollbar", { name: "Horizontal graph scroll" })).toBeInTheDocument();
    expect(screen.getByRole("scrollbar", { name: "Vertical graph scroll" })).toBeInTheDocument();
  });

  it("filters by sidebar category, collapses sidebar, searches, and changes layout/spacing", async () => {
    seedFixtureGraph();
    await openKnowledgeGraph();
    await screen.findByLabelText("Knowledge Graph network canvas");

    const sidebar = screen.getByRole("complementary", { name: "Knowledge graph categories" });
    fireEvent.click(within(sidebar).getByRole("button", { name: /Browser Activity/ }));
    await waitFor(() => {
      const last = backend.calls.filter((c) => c.command === "get_knowledge_graph").pop();
      expect(last?.args).toMatchObject({
        query: { categories: ["website", "page", "search"] },
      });
    });

    fireEvent.click(within(sidebar).getByRole("button", { name: "Collapse categories" }));
    expect(within(sidebar).queryByRole("button", { name: /Applications/ })).toBeNull();
    fireEvent.click(within(sidebar).getByRole("button", { name: "Expand categories" }));
    expect(within(sidebar).getByRole("button", { name: /Applications/ })).toBeInTheDocument();

    // Search query submits to backend.
    fireEvent.change(screen.getByRole("searchbox", { name: "Search graph" }), {
      target: { value: "google" },
    });
    fireEvent.click(within(screen.getByRole("search")).getByRole("button", { name: "Search" }));
    await waitFor(() => {
      const last = backend.calls.filter((c) => c.command === "get_knowledge_graph").pop();
      expect(last?.args).toMatchObject({ query: { search: "google" } });
    });

    // Layout mode & spacing adjustment update cleanly.
    fireEvent.change(screen.getByRole("combobox", { name: "Layout mode" }), {
      target: { value: "clustered" },
    });
    fireEvent.change(screen.getByRole("slider", { name: "Node spacing" }), {
      target: { value: "1.8" },
    });
    expect(screen.getByRole("combobox", { name: "Layout mode" })).toHaveValue("clustered");
  });
});

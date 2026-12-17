import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type * as Ipc from "../lib/ipc";
import { FakeBackend, fixtureActivity } from "../test/fakeBackend";
import { App } from "./App";

let backend = new FakeBackend();

vi.mock("../lib/ipc", async (importOriginal) => {
  const real = await importOriginal<typeof Ipc>();
  return {
    ...real,
    call: (command: string, args?: unknown) => backend.handle(command, args),
  };
});

beforeEach(() => {
  backend = new FakeBackend();
});

async function renderApp() {
  render(<App />);
  await screen.findByText("Not recording", { selector: ".capture-state" });
}

describe("App shell", () => {
  it("opens on the timeline with all lanes", async () => {
    await renderApp();
    expect(screen.getByRole("heading", { level: 1, name: "Timeline" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Timeline" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    for (const lane of ["Applications", "Files", "Browser", "Git", "Screenshots"]) {
      expect(screen.getByRole("rowheader", { name: lane })).toBeInTheDocument();
    }
    expect(await screen.findByText("No activity recorded for this day")).toBeInTheDocument();
    expect(screen.getByText("Nothing is recorded unless you start recording.")).toBeInTheDocument();
  });

  it("navigates between views", async () => {
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Privacy" }));
    expect(screen.getByRole("heading", { level: 1, name: "Privacy" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Search" }));
    expect(screen.getByRole("searchbox", { name: "Search activity" })).toBeInTheDocument();
  });

  it("does not allow navigating into the future", async () => {
    await renderApp();
    expect(screen.getByRole("button", { name: "Next day" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Previous day" }));
    expect(screen.getByRole("button", { name: "Next day" })).toBeEnabled();
  });
});

describe("capture controls", () => {
  it("start, pause, resume and stop reflect the backend state", async () => {
    await renderApp();
    const controls = screen.getByRole("region", { name: "Activity capture" });
    const indicator = screen.getByTestId("capture-indicator");

    fireEvent.click(within(controls).getByRole("button", { name: "Start recording" }));
    await within(controls).findByRole("button", { name: "Pause" });
    expect(indicator).toHaveTextContent("Recording");
    expect(within(controls).getByText("Closing this window stops recording.")).toBeInTheDocument();

    fireEvent.click(within(controls).getByRole("button", { name: "Pause" }));
    await within(controls).findByRole("button", { name: "Resume" });
    expect(indicator).toHaveTextContent("Paused");

    fireEvent.click(within(controls).getByRole("button", { name: "Resume" }));
    await within(controls).findByRole("button", { name: "Pause" });

    fireEvent.click(within(controls).getByRole("button", { name: "Stop" }));
    await within(controls).findByRole("button", { name: "Start recording" });
    expect(indicator).toHaveTextContent("Not recording");
    expect(backend.calls.map((c) => c.command)).toEqual(
      expect.arrayContaining(["start_capture", "pause_capture", "resume_capture", "stop_capture"]),
    );
  });

  it("shows a clear message when the backend is unreachable", async () => {
    backend.handle = () => Promise.reject(new Error("unreachable"));
    render(<App />);
    expect(await screen.findAllByText("Backend unavailable")).not.toHaveLength(0);
    expect(screen.queryByRole("button", { name: "Start recording" })).not.toBeInTheDocument();
  });
});

describe("timeline data", () => {
  it("lists recorded activities with application names and titles", async () => {
    backend.activities = [
      fixtureActivity({ id: 1, app_name: "Fixture Editor", title: "notes.txt - Fixture Editor" }),
      fixtureActivity({
        id: 2,
        app_name: "Fixture Browser",
        title: "",
        ended_at: Date.now() - 1_000,
        end_reason: "switched",
      }),
    ];
    await renderApp();
    const table = await screen.findByRole("table", { name: "" });
    expect(within(table).getByText("Fixture Editor")).toBeInTheDocument();
    expect(within(table).getByText("notes.txt - Fixture Editor")).toBeInTheDocument();
    expect(within(table).getByText("(no window title)")).toBeInTheDocument();
    expect(within(table).getByText("In progress")).toBeInTheDocument();
    expect(within(table).getByText("Switched")).toBeInTheDocument();
  });
});

describe("privacy controls", () => {
  it("adds and removes an excluded application", async () => {
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Privacy" }));
    const input = await screen.findByRole("textbox", { name: "Add excluded applications" });
    fireEvent.change(input, { target: { value: "Fixture.EXE" } });
    fireEvent.submit(input.closest("form") as HTMLFormElement);
    const list = await screen.findByRole("list", { name: "Excluded applications" });
    expect(within(list).getByText("fixture.exe")).toBeInTheDocument();
    fireEvent.click(within(list).getByRole("button", { name: "Remove" }));
    await waitFor(() => {
      expect(screen.queryByRole("list", { name: "Excluded applications" })).toBeNull();
    });
  });

  it("shows backend validation errors", async () => {
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Privacy" }));
    const input = await screen.findByRole("textbox", { name: "Add excluded applications" });
    fireEvent.change(input, { target: { value: "C:\\x\\app.exe" } });
    fireEvent.submit(input.closest("form") as HTMLFormElement);
    expect(await screen.findByRole("alert")).toHaveTextContent("value: not a path");
  });

  it("does nothing when the folder dialog is cancelled", async () => {
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Privacy" }));
    await act(async () => {
      fireEvent.click(await screen.findByRole("button", { name: "Add folder…" }));
    });
    expect(screen.getByText(/No folders are monitored/)).toBeInTheDocument();
    expect(backend.calls.some((c) => c.command === "approve_folder")).toBe(true);
  });
});

describe("projects", () => {
  it("shows an empty state without projects", async () => {
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Projects" }));
    expect(await screen.findByText("No projects yet")).toBeInTheDocument();
  });

  it("removes a project only after the in-app confirmation", async () => {
    backend.projects = [
      {
        id: 7,
        name: "Example",
        root_path: "C:/example/project",
        git_path: null,
        created_at: 0,
      },
    ];
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Projects" }));
    fireEvent.click(await screen.findByRole("button", { name: "Remove" }));
    const box = screen.getByRole("alertdialog", { name: "Confirm project removal" });
    fireEvent.click(within(box).getByRole("button", { name: "Cancel" }));
    expect(backend.calls.some((c) => c.command === "remove_project")).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    fireEvent.click(screen.getByRole("button", { name: "Remove project" }));
    expect(await screen.findByText("No projects yet")).toBeInTheDocument();
    expect(backend.projects).toHaveLength(0);
  });
});

describe("data deletion", () => {
  async function openSettings() {
    await renderApp();
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    return screen.findByRole("form", { name: "Delete all recorded activity" });
  }

  it("deletes everything only after the confirmation phrase is typed", async () => {
    backend.activities = [fixtureActivity({ id: 1 }), fixtureActivity({ id: 2 })];
    const form = await openSettings();
    const button = within(form).getByRole("button", { name: "Delete all activity" });
    expect(button).toBeDisabled();
    const input = within(form).getByRole("textbox", { name: "Type DELETE ALL to confirm" });
    fireEvent.change(input, { target: { value: "delete all" } });
    expect(button).toBeDisabled();
    fireEvent.change(input, { target: { value: "DELETE ALL" } });
    expect(button).toBeEnabled();
    fireEvent.click(button);
    expect(await screen.findByText("Deleted 2 activities.")).toBeInTheDocument();
    expect(backend.activities).toHaveLength(0);
    expect(screen.getByText(/Deletion is permanent/)).toBeInTheDocument();
  });

  it("asks in the app before deleting a date range and sends local-day bounds", async () => {
    backend.activities = [fixtureActivity({ id: 1 })];
    await openSettings();
    const confirm = vi.spyOn(window, "confirm");
    const form = screen.getByRole("form", { name: "Delete a date range" });
    fireEvent.click(within(form).getByRole("button", { name: "Delete range…" }));
    const box = await screen.findByRole("alertdialog", { name: "Confirm deletion" });
    expect(box).toHaveTextContent(/cannot be undone/);
    expect(backend.calls.some((c) => c.command === "delete_activity_range")).toBe(false);

    fireEvent.click(within(box).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(backend.calls.some((c) => c.command === "delete_activity_range")).toBe(false);

    fireEvent.click(within(form).getByRole("button", { name: "Delete range…" }));
    fireEvent.click(
      within(await screen.findByRole("alertdialog")).getByRole("button", {
        name: "Delete permanently",
      }),
    );
    expect(await screen.findByText("Deleted 1 activity.")).toBeInTheDocument();
    const call = backend.calls.find((c) => c.command === "delete_activity_range");
    const { start, end } = call?.args as { start: number; end: number };
    const midnight = new Date();
    midnight.setHours(0, 0, 0, 0);
    expect(start).toBe(midnight.getTime());
    expect(end - start).toBeGreaterThanOrEqual(23 * 3_600_000);
    expect(confirm).not.toHaveBeenCalled();
    confirm.mockRestore();
  });

  it("disables deletion while recording", async () => {
    backend.capture = { ...backend.capture, state: "running" };
    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Settings" }));
    expect(
      await screen.findByText("Pause or stop recording to delete activity."),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Delete range…" })).toBeDisabled();
  });
});

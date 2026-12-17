import { describe, expect, it } from "vitest";
import { Deduper, describeStatus, isRecordable, makeEvent, stripUrl } from "./core.js";

const tab = (over = {}) => ({
  id: 4,
  url: "https://www.example.com/a/b?q=secret&t=1#frag",
  title: "Example",
  incognito: false,
  ...over,
});

describe("extension core", () => {
  it("only reports http(s) pages in normal windows", () => {
    expect(isRecordable(tab())).toBe(true);
    expect(isRecordable(tab({ incognito: true }))).toBe(false);
    for (const url of [
      "chrome://settings",
      "file:///C:/x.txt",
      "about:blank",
      "chrome-extension://x/p.html",
      undefined,
    ]) {
      expect(isRecordable(tab({ url }))).toBe(false);
    }
    expect(makeEvent("navigation", tab({ incognito: true }), 1)).toBeNull();
  });

  it("strips credentials, query and fragment before sending", () => {
    expect(stripUrl("https://user:pw@example.com/p?x=1#y")).toBe("https://example.com/p");
    expect(stripUrl("not a url")).toBeNull();
    const event = makeEvent("activation", tab(), 1234);
    expect(event).toEqual({
      type: "event",
      v: 1,
      kind: "activation",
      url: "https://www.example.com/a/b",
      title: "Example",
      tab_id: 4,
      incognito: false,
      ts: 1234,
    });
    expect(Object.keys(event)).not.toContain("content");
  });

  it("drops repeats of the last page", () => {
    const d = new Deduper();
    const a = makeEvent("navigation", tab(), 1);
    expect(d.shouldSend(a)).toBe(true);
    expect(d.shouldSend({ ...a, ts: 2 })).toBe(false);
    expect(d.shouldSend(makeEvent("navigation", tab({ title: "Other" }), 3))).toBe(true);
    d.reset();
    expect(d.shouldSend(a)).toBe(true);
  });

  it("describes every connection state", () => {
    expect(describeStatus({ pausedHere: true }).label).toBe("Paused in this browser");
    expect(
      describeStatus({ pausedHere: false, error: "Specified native messaging host not found." })
        .label,
    ).toBe("Not connected");
    expect(describeStatus({ pausedHere: false, error: "app_not_running" }).label).toBe(
      "App not reachable",
    );
    const status = (s) =>
      describeStatus({ pausedHere: false, reply: { ok: true, status: s } }).label;
    expect(status({ enabled: false, paused: false, recording: true })).toBe(
      "Turned off in the app",
    );
    expect(status({ enabled: true, paused: true, recording: true })).toBe("Paused in the app");
    expect(status({ enabled: true, paused: false, recording: false })).toBe("App is not recording");
    expect(status({ enabled: true, paused: false, recording: true })).toBe(
      "Recording browser activity",
    );
  });
});

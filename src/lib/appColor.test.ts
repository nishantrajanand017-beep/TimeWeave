import { describe, expect, it } from "vitest";
import { APP_COLORS, colorForApp } from "./appColor";

describe("colorForApp", () => {
  it("is stable and uses the palette", () => {
    expect(colorForApp("chrome.exe")).toBe(colorForApp("chrome.exe"));
    expect(APP_COLORS).toContain(colorForApp("code.exe"));
  });

  it("spreads common apps over several colors", () => {
    const apps = [
      "chrome.exe",
      "code.exe",
      "explorer.exe",
      "slack.exe",
      "excel.exe",
      "winword.exe",
    ];
    expect(new Set(apps.map(colorForApp)).size).toBeGreaterThanOrEqual(3);
  });
});

import { describe, expect, it } from "vitest";
import buildRs from "../../src-tauri/build.rs?raw";
import capability from "../../src-tauri/capabilities/default.json";
import { COMMAND_NAMES } from "./commands";

function rustCommands(): string[] {
  const block = /const COMMANDS: &\[&str\] = &\[([\s\S]*?)\];/.exec(buildRs)?.[1] ?? "";
  return [...block.matchAll(/"([a-z_]+)"/g)].map((m) => m[1] ?? "");
}

describe("command contract", () => {
  it("matches the commands registered in src-tauri/build.rs", () => {
    expect([...COMMAND_NAMES].sort()).toEqual(rustCommands().sort());
  });

  it("every command is granted, and no plugin permission is", () => {
    const granted = capability.permissions;
    for (const name of COMMAND_NAMES) {
      expect(granted).toContain(`allow-${name.replaceAll("_", "-")}`);
    }
    expect(granted.filter((p) => !p.startsWith("allow-"))).toEqual(["core:default"]);
  });
});

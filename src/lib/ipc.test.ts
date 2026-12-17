import { describe, expect, it } from "vitest";
import { CommandError, call, toCommandError } from "./ipc";

describe("ipc", () => {
  it("normalizes backend error payloads", () => {
    const err = toCommandError({ code: "invalid_input", message: "bad" });
    expect(err).toBeInstanceOf(CommandError);
    expect(err.code).toBe("invalid_input");
    expect(err.message).toBe("bad");
  });

  it("wraps unknown errors as internal", () => {
    expect(toCommandError(new Error("boom")).code).toBe("internal");
    expect(toCommandError("text").message).toBe("text");
  });

  it("refuses to call outside the desktop shell", async () => {
    await expect(call("get_app_info")).rejects.toMatchObject({ code: "unsupported_platform" });
  });
});

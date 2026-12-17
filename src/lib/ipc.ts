/**
 * Typed wrapper around Tauri `invoke`. All frontend → backend calls go
 * through `call`, so command names and payloads are checked against
 * `CommandMap` at compile time and errors are normalized at runtime.
 */

import { invoke, isTauri } from "@tauri-apps/api/core";
import type {
  CommandErrorPayload,
  CommandMap,
  CommandName,
  ErrorCode,
} from "../contracts/commands";

export class CommandError extends Error {
  readonly code: ErrorCode;

  constructor(payload: CommandErrorPayload) {
    super(payload.message);
    this.name = "CommandError";
    this.code = payload.code;
  }
}

function isCommandErrorPayload(value: unknown): value is CommandErrorPayload {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as Record<string, unknown>).code === "string" &&
    typeof (value as Record<string, unknown>).message === "string"
  );
}

export function toCommandError(error: unknown): CommandError {
  if (error instanceof CommandError) return error;
  if (isCommandErrorPayload(error)) return new CommandError(error);
  const message = error instanceof Error ? error.message : String(error);
  return new CommandError({ code: "internal", message });
}

/** True when running inside the desktop shell (false in a plain browser). */
export function hasNativeBackend(): boolean {
  return isTauri();
}

export async function call<K extends CommandName>(
  command: K,
  ...args: CommandMap[K]["args"] extends Record<string, never> ? [] : [CommandMap[K]["args"]]
): Promise<CommandMap[K]["result"]> {
  if (!hasNativeBackend()) {
    throw new CommandError({
      code: "unsupported_platform",
      message: "The native backend is only available inside the desktop app.",
    });
  }
  try {
    return await invoke<CommandMap[K]["result"]>(command, args[0]);
  } catch (error: unknown) {
    throw toCommandError(error);
  }
}

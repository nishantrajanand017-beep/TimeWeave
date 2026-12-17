import { useEffect, useState } from "react";
import type { CommandMap, CommandName } from "../contracts/commands";
import { type CommandError, call, toCommandError } from "./ipc";

export type CommandState<T> =
  { status: "loading" } | { status: "ok"; data: T } | { status: "error"; error: CommandError };

/** Run an argument-less command once on mount. */
export function useCommand<K extends CommandName>(
  command: K & (CommandMap[K]["args"] extends Record<string, never> ? K : never),
): CommandState<CommandMap[K]["result"]> {
  const [state, setState] = useState<CommandState<CommandMap[K]["result"]>>({
    status: "loading",
  });

  useEffect(() => {
    let active = true;
    (call as (c: K) => Promise<CommandMap[K]["result"]>)(command).then(
      (data) => {
        if (active) setState({ status: "ok", data });
      },
      (error: unknown) => {
        if (active) setState({ status: "error", error: toCommandError(error) });
      },
    );
    return () => {
      active = false;
    };
  }, [command]);

  return state;
}

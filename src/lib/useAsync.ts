import { type DependencyList, useCallback, useEffect, useState } from "react";
import type { CommandState } from "./useCommand";
import { toCommandError } from "./ipc";

/**
 * Run `load` on mount and whenever `deps` change; `reload()` runs it again.
 * Stale responses (from a previous `deps` value) are ignored.
 */
export function useAsync<T>(
  load: () => Promise<T>,
  deps: DependencyList,
): [CommandState<T>, () => void] {
  const [state, setState] = useState<CommandState<T>>({ status: "loading" });
  const [nonce, setNonce] = useState(0);

  useEffect(() => {
    let active = true;
    load().then(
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
    // eslint-disable-next-line react-hooks/exhaustive-deps -- deps are supplied by the caller
  }, [...deps, nonce]);

  const reload = useCallback(() => {
    setNonce((n) => n + 1);
  }, []);
  return [state, reload];
}

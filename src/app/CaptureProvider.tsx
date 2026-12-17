import { type ReactNode, useCallback, useEffect, useState } from "react";
import type { CaptureStatus } from "../contracts/records";
import { type CommandError, call, toCommandError } from "../lib/ipc";
import { type CaptureAction, CaptureContext } from "./capture";

const POLL_MS = 2_000;

const COMMAND = {
  start: "start_capture",
  pause: "pause_capture",
  resume: "resume_capture",
  stop: "stop_capture",
} as const;

export function CaptureProvider({ children }: { children: ReactNode }) {
  const [status, setStatus] = useState<CaptureStatus | null>(null);
  const [error, setError] = useState<CommandError | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    const poll = () => {
      call("get_capture_status").then(
        (s) => {
          if (!active) return;
          setStatus(s);
          setError(null);
        },
        (e: unknown) => {
          if (!active) return;
          setStatus(null);
          setError(toCommandError(e));
        },
      );
    };
    poll();
    const id = window.setInterval(poll, POLL_MS);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, []);

  const run = useCallback(async (action: CaptureAction) => {
    setBusy(true);
    try {
      setStatus(await call(COMMAND[action]));
      setError(null);
    } catch (e: unknown) {
      setError(toCommandError(e));
    } finally {
      setBusy(false);
    }
  }, []);

  return (
    <CaptureContext.Provider value={{ status, error, busy, run }}>
      {children}
    </CaptureContext.Provider>
  );
}

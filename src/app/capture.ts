/**
 * Capture status shared by the whole UI (see `CaptureProvider`).
 *
 * The status is polled from the backend (never assumed), so the indicator
 * always reflects what the capture engine is actually doing.
 */

import { createContext, useContext } from "react";
import type { CaptureStatus } from "../contracts/records";
import type { CommandError } from "../lib/ipc";

export type CaptureAction = "start" | "pause" | "resume" | "stop";

export interface CaptureContextValue {
  /** `null` until the first response (or when the backend is unreachable). */
  status: CaptureStatus | null;
  /** Error from the last poll or action. */
  error: CommandError | null;
  busy: boolean;
  run: (action: CaptureAction) => Promise<void>;
}

export const CaptureContext = createContext<CaptureContextValue | null>(null);

export function useCapture(): CaptureContextValue {
  const value = useContext(CaptureContext);
  if (!value) throw new Error("useCapture must be used inside <CaptureProvider>");
  return value;
}

export const CAPTURE_LABEL = {
  running: "Recording",
  paused: "Paused",
  stopped: "Not recording",
} as const;

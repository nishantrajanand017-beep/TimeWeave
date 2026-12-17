import { CAPTURE_LABEL, useCapture } from "./capture";

/**
 * Start / pause / resume / stop, plus the current state in words. Shown in
 * the sidebar so it is reachable from every view.
 */
export function CaptureControls() {
  const { status, error, busy, run } = useCapture();
  const state = status?.state;

  return (
    <section className="capture-controls" aria-label="Activity capture">
      <p className="capture-state" role="status">
        <span className="status-dot" data-state={state ?? "unknown"} aria-hidden="true" />
        {state ? CAPTURE_LABEL[state] : error ? "Backend unavailable" : "…"}
      </p>
      {state && (
        <div className="capture-buttons">
          {state === "stopped" && (
            <button
              type="button"
              className="button button-primary"
              disabled={busy}
              onClick={() => void run("start")}
            >
              Start recording
            </button>
          )}
          {state === "running" && (
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => void run("pause")}
            >
              Pause
            </button>
          )}
          {state === "paused" && (
            <button
              type="button"
              className="button button-primary"
              disabled={busy}
              onClick={() => void run("resume")}
            >
              Resume
            </button>
          )}
          {state !== "stopped" && (
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => void run("stop")}
            >
              Stop
            </button>
          )}
        </div>
      )}
      {status?.last_error && <p className="capture-error">{status.last_error}</p>}
      {error && status && <p className="capture-error">{error.message}</p>}
      {state && state !== "stopped" && (
        <p className="capture-note">Closing this window stops recording.</p>
      )}
    </section>
  );
}

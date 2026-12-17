import { useState } from "react";
import type { BrowserStatus } from "../contracts/records";
import { formatDateTime } from "../lib/format";
import { call, toCommandError } from "../lib/ipc";
import { useAsync } from "../lib/useAsync";

/** Settings panel for the Chrome extension connection. Off by default. */
export function BrowserIntegrationPanel() {
  const [loaded, reload] = useAsync(() => call("get_browser_status"), []);
  const [override, setOverride] = useState<BrowserStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const status = override ?? (loaded.status === "ok" ? loaded.data : null);

  async function apply(action: () => Promise<BrowserStatus>) {
    setBusy(true);
    setError(null);
    try {
      setOverride(await action());
    } catch (e: unknown) {
      setError(toCommandError(e).message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="panel" aria-labelledby="browser-title">
      <h2 className="panel-title" id="browser-title">
        Browser activity (Chrome)
      </h2>
      {loaded.status === "loading" && !status && <p className="muted">Loading…</p>}
      {loaded.status === "error" && !status && (
        <p className="inline-notice" role="alert">
          {loaded.error.message}
        </p>
      )}
      {status && (
        <>
          <p className="browser-state" data-state={stateOf(status)} role="status">
            {describe(status)}
          </p>
          <p className="muted">
            Records the address (without query string), domain and title of the active tab, and when
            you switch tabs. Never page contents, form fields, passwords, keystrokes or incognito
            windows. Data goes only to this app over a local connection.
          </p>
          <div className="view-actions browser-actions">
            <button
              type="button"
              className={status.enabled ? "button" : "button button-primary"}
              disabled={busy}
              onClick={() => {
                void apply(() => call("set_browser_integration", { enabled: !status.enabled }));
              }}
            >
              {status.enabled ? "Turn off" : "Turn on"}
            </button>
            <button
              type="button"
              className="button"
              disabled={busy || !status.enabled}
              onClick={() => {
                void apply(() => call("set_browser_paused", { paused: !status.paused }));
              }}
            >
              {status.paused ? "Resume" : "Pause"}
            </button>
            <button
              type="button"
              className="button"
              disabled={busy}
              onClick={() => {
                setOverride(null);
                reload();
              }}
            >
              Refresh
            </button>
          </div>
          {error && (
            <p className="inline-notice" role="alert">
              {error}
            </p>
          )}
          <dl className="detail-fields">
            <dt>Last page recorded</dt>
            <dd>{status.last_event_at ? formatDateTime(status.last_event_at) : "None yet"}</dd>
            <dt>Extension last connected</dt>
            <dd>
              {status.last_contact_at
                ? formatDateTime(status.last_contact_at)
                : "Not since the app started"}
            </dd>
            <dt>Chrome registration</dt>
            <dd>{status.host_registered ? "Registered for this user" : "Not registered"}</dd>
            <dt>Extension ID</dt>
            <dd className="mono">{status.extension_id}</dd>
          </dl>
          <h3 className="detail-section">Install the extension</h3>
          <ol className="setup-steps">
            <li>Turn on browser activity above.</li>
            <li>
              In Chrome, open <span className="mono">chrome://extensions</span> and turn on{" "}
              <strong>Developer mode</strong>.
            </li>
            <li>
              Click <strong>Load unpacked</strong> and choose the folder{" "}
              {status.extension_folder ? (
                <span className="mono break">{status.extension_folder}</span>
              ) : (
                <span className="mono">extension/chrome</span>
              )}
              .
            </li>
            <li>
              Check that the extension ID is <span className="mono">{status.extension_id}</span>,
              then restart Chrome once so it finds the app.
            </li>
            <li>Start recording in this app. The extension's toolbar button shows its state.</li>
          </ol>
        </>
      )}
    </div>
  );
}

function stateOf(s: BrowserStatus): string {
  if (!s.enabled) return "off";
  if (s.paused || !s.recording) return "paused";
  return "on";
}

function describe(s: BrowserStatus): string {
  if (!s.enabled) return "Off. Nothing from the browser is accepted.";
  if (s.paused) return "Paused. Pages are not recorded until you resume.";
  if (!s.recording) return "On. Pages are recorded while recording is running.";
  return "On and recording.";
}

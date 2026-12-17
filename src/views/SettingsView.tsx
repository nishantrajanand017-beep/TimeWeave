import { type SubmitEvent, useState } from "react";
import { useCapture } from "../app/capture";
import { ViewHeader } from "../components/ViewHeader";
import type { Availability } from "../contracts/commands";
import type { CaptureSettings } from "../contracts/records";
import { call, toCommandError } from "../lib/ipc";
import { BrowserIntegrationPanel } from "./BrowserIntegration";
import { LocalAiPanel } from "./LocalAiPanel";
import { DataDeletionPanel } from "./DataDeletion";
import { useAsync } from "../lib/useAsync";
import { useCommand } from "../lib/useCommand";

const AVAILABILITY_LABEL: Record<Availability, string> = {
  ready: "Ready",
  disabled: "Off",
  not_implemented: "Not available",
  unsupported: "Unavailable",
};

const FIELDS: {
  key: keyof CaptureSettings;
  label: string;
  unit: string;
  min: number;
  max: number;
}[] = [
  {
    key: "poll_interval_ms",
    label: "Check the active window every",
    unit: "ms",
    min: 250,
    max: 10_000,
  },
  {
    key: "idle_threshold_secs",
    label: "Treat as idle after",
    unit: "seconds",
    min: 30,
    max: 3_600,
  },
  {
    key: "session_gap_minutes",
    label: "Start a new session after",
    unit: "minutes away",
    min: 1,
    max: 240,
  },
];

export function SettingsView() {
  const { status: capture } = useCapture();
  const [status] = useAsync(() => call("get_subsystem_status"), [capture?.state]);
  const info = useCommand("get_app_info");
  const db = useCommand("get_database_info");

  return (
    <section className="view">
      <ViewHeader title="Settings" />
      <div className="panel">
        <h2 className="panel-title">Components</h2>
        {status.status === "loading" && <p className="muted">Loading…</p>}
        {status.status === "error" && <p className="inline-notice">{status.error.message}</p>}
        {status.status === "ok" && (
          <table className="table">
            <thead>
              <tr>
                <th scope="col">Component</th>
                <th scope="col">Status</th>
                <th scope="col">Detail</th>
              </tr>
            </thead>
            <tbody>
              {status.data.map((s) => (
                <tr key={s.id}>
                  <td>{s.label}</td>
                  <td>
                    <span className="badge" data-availability={s.availability}>
                      {AVAILABILITY_LABEL[s.availability]}
                    </span>
                  </td>
                  <td className="muted">{s.detail}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      <CaptureSettingsPanel />
      <BrowserIntegrationPanel />
      <LocalAiPanel />

      <div className="panel">
        <h2 className="panel-title">Data</h2>
        {db.status === "error" && <p className="inline-notice">{db.error.message}</p>}
        {db.status === "ok" && (
          <>
            <dl className="definition-list">
              <dt>Database</dt>
              <dd className="mono">{db.data.path}</dd>
              <dt>Schema</dt>
              <dd>v{db.data.schema_version}</dd>
              <dt>Full-text index</dt>
              <dd>{db.data.fts5 ? "Available (SQLite FTS5)" : "Unavailable"}</dd>
            </dl>
            {db.data.recovered_from && (
              <p className="inline-notice" role="alert">
                The previous database could not be read and was moved to{" "}
                <span className="mono">{db.data.recovered_from}</span>. A new, empty database was
                created.
              </p>
            )}
          </>
        )}
      </div>

      <DataDeletionPanel />

      {info.status === "ok" && (
        <div className="panel">
          <h2 className="panel-title">About</h2>
          <dl className="definition-list">
            <dt>Version</dt>
            <dd>{info.data.version}</dd>
            <dt>Platform</dt>
            <dd>{info.data.platform}</dd>
            <dt>Event schema</dt>
            <dd>v{info.data.event_schema_version}</dd>
          </dl>
        </div>
      )}
    </section>
  );
}

function CaptureSettingsPanel() {
  const [loaded] = useAsync(() => call("get_capture_settings"), []);
  return (
    <div className="panel">
      <h2 className="panel-title">Capture</h2>
      {loaded.status === "error" && <p className="inline-notice">{loaded.error.message}</p>}
      {loaded.status === "ok" && <CaptureSettingsForm initial={loaded.data} />}
    </div>
  );
}

function CaptureSettingsForm({ initial }: { initial: CaptureSettings }) {
  const [draft, setDraft] = useState<CaptureSettings>(initial);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  async function save(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault();
    try {
      setDraft(await call("update_capture_settings", { settings: draft }));
      setMessage({ ok: true, text: "Saved." });
    } catch (e: unknown) {
      setMessage({ ok: false, text: toCommandError(e).message });
    }
  }

  return (
    <form
      className="settings-form"
      onSubmit={(e) => {
        void save(e);
      }}
    >
      {FIELDS.map((f) => (
        <label key={f.key} className="settings-field">
          <span>{f.label}</span>
          <input
            className="input input-number"
            type="number"
            min={f.min}
            max={f.max}
            required
            value={draft[f.key]}
            onChange={(e) => {
              setDraft({ ...draft, [f.key]: Number(e.target.value) });
              setMessage(null);
            }}
          />
          <span className="muted">{f.unit}</span>
        </label>
      ))}
      <div className="settings-actions">
        <button type="submit" className="button button-primary">
          Save
        </button>
        {message && (
          <span className={message.ok ? "muted" : "inline-error"} role="status">
            {message.text}
          </span>
        )}
      </div>
    </form>
  );
}

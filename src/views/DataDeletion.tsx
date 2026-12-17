import { type SubmitEvent, useState } from "react";
import { useCapture } from "../app/capture";
import type { DeletionReport } from "../contracts/records";
import { addDays } from "../lib/date";
import { call, toCommandError } from "../lib/ipc";

/** Must match `dtm_runtime::DELETE_ALL_CONFIRMATION`. */
export const DELETE_ALL_PHRASE = "DELETE ALL";

function toInputDate(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${String(d.getFullYear())}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** Local midnight of a `YYYY-MM-DD` input value. */
function fromInputDate(value: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!m) return null;
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
}

function describe(r: DeletionReport): string {
  const parts = [
    [r.activities, "activity", "activities"],
    [r.sessions, "session", "sessions"],
    [r.file_events, "file change", "file changes"],
    [r.git_events, "Git event", "Git events"],
    [r.app_events, "application event", "application events"],
    [r.screenshots, "screenshot", "screenshots"],
  ] as const;
  const nonZero = parts
    .filter(([n]) => n > 0)
    .map(([n, one, many]) => `${String(n)} ${n === 1 ? one : many}`);
  return nonZero.length === 0
    ? "Nothing was recorded in that period."
    : `Deleted ${nonZero.join(", ")}.`;
}

export function DataDeletionPanel() {
  const { status } = useCapture();
  const recording = status?.state === "running";
  const today = toInputDate(new Date());
  const [from, setFrom] = useState(today);
  const [to, setTo] = useState(today);
  const [phrase, setPhrase] = useState("");
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  // A pending range deletion waiting for the in-app confirmation. (The
  // WebView's window.confirm is not a reliable blocking dialog, so it is not used.)
  const [pending, setPending] = useState<{ start: number; end: number; label: string } | null>(
    null,
  );

  async function run(action: () => Promise<DeletionReport>) {
    setBusy(true);
    try {
      setMessage({ ok: true, text: describe(await action()) });
    } catch (e: unknown) {
      setMessage({ ok: false, text: toCommandError(e).message });
    } finally {
      setBusy(false);
    }
  }

  function requestRangeDeletion(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault();
    const start = fromInputDate(from);
    const last = fromInputDate(to);
    if (!start || !last || last < start) {
      setMessage({ ok: false, text: "Choose a start date on or before the end date." });
      return;
    }
    setMessage(null);
    setPending({
      start: start.getTime(),
      end: addDays(last, 1).getTime(),
      label: from === to ? from : `${from} to ${to}`,
    });
  }

  async function confirmRangeDeletion() {
    if (!pending) return;
    const { start, end } = pending;
    setPending(null);
    await run(() => call("delete_activity_range", { start, end }));
  }

  async function deleteAll(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault();
    await run(() => call("delete_all_activity", { confirmation: phrase }));
    setPhrase("");
  }

  return (
    <div className="panel">
      <h2 className="panel-title">Delete recorded activity</h2>
      <p className="muted">
        Deletion is permanent. Deleted activity, sessions, file changes, Git events and screenshots
        cannot be recovered. Projects, privacy rules and settings are kept.
      </p>
      {recording && (
        <p className="inline-notice" role="status">
          Pause or stop recording to delete activity.
        </p>
      )}
      <form
        className="inline-form deletion-form"
        aria-label="Delete a date range"
        onSubmit={requestRangeDeletion}
      >
        <label className="deletion-field">
          <span>From</span>
          <input
            className="input"
            type="date"
            required
            max={today}
            value={from}
            onChange={(e) => {
              setFrom(e.target.value);
            }}
          />
        </label>
        <label className="deletion-field">
          <span>To</span>
          <input
            className="input"
            type="date"
            required
            max={today}
            value={to}
            onChange={(e) => {
              setTo(e.target.value);
            }}
          />
        </label>
        <button type="submit" className="button button-danger" disabled={recording || busy}>
          Delete range…
        </button>
      </form>
      {pending && (
        <div className="confirm-box" role="alertdialog" aria-label="Confirm deletion">
          <p>Permanently delete all activity recorded on {pending.label}? This cannot be undone.</p>
          <div className="inline-form">
            <button
              type="button"
              className="button button-danger"
              disabled={recording || busy}
              onClick={() => void confirmRangeDeletion()}
            >
              Delete permanently
            </button>
            <button
              type="button"
              className="button"
              onClick={() => {
                setPending(null);
              }}
            >
              Cancel
            </button>
          </div>
        </div>
      )}
      <form
        className="inline-form deletion-form"
        aria-label="Delete all recorded activity"
        onSubmit={(e) => {
          void deleteAll(e);
        }}
      >
        <input
          className="input"
          aria-label={`Type ${DELETE_ALL_PHRASE} to confirm`}
          placeholder={`Type ${DELETE_ALL_PHRASE} to confirm`}
          autoComplete="off"
          value={phrase}
          onChange={(e) => {
            setPhrase(e.target.value);
          }}
        />
        <button
          type="submit"
          className="button button-danger"
          disabled={recording || busy || phrase !== DELETE_ALL_PHRASE}
        >
          Delete all activity
        </button>
      </form>
      {message && (
        <p className={message.ok ? "muted" : "inline-error"} role="status">
          {message.text}
        </p>
      )}
    </div>
  );
}

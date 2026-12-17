import { useRef, useState } from "react";
import type { GroundedReply, Reference, SummaryRequest } from "../contracts/records";
import { call, toCommandError } from "../lib/ipc";
import { GroundedReplyView } from "./GroundedReply";
import { STOPPED_WAITING, Waiting } from "./Waiting";

/**
 * "Summarize" for whatever the timeline shows (day, week, month, filtered
 * to a session, project or application). Runs only when clicked.
 */
export function SummaryPanel({
  request,
  onOpenReference,
}: {
  /** `null` while the view has no range to summarize. */
  request: SummaryRequest | null;
  onOpenReference: (r: Reference) => void;
}) {
  const key = request ? JSON.stringify(request.filter) : "";
  const [state, setState] = useState<{
    key: string;
    reply: GroundedReply | null;
    error: string | null;
    busy: boolean;
  }>({ key: "", reply: null, error: null, busy: false });
  // A different range or filter starts fresh.
  const current = state.key === key ? state : { key, reply: null, error: null, busy: false };

  // Results of an earlier run (stopped, or for another range) are ignored.
  const runs = useRef(0);

  async function run() {
    if (!request) return;
    const id = ++runs.current;
    setState({ key, reply: null, error: null, busy: true });
    try {
      const reply = await call("summarize_activity", { request });
      if (id === runs.current) setState((s) => (s.key === key ? { ...s, reply, busy: false } : s));
    } catch (e: unknown) {
      const error = toCommandError(e).message;
      if (id === runs.current) setState((s) => (s.key === key ? { ...s, error, busy: false } : s));
    }
  }

  function stop() {
    runs.current++;
    setState({ key, reply: null, error: STOPPED_WAITING, busy: false });
  }

  return (
    <div className="panel summary-panel" aria-label="Activity summary">
      <div className="panel-heading">
        <h2 className="panel-title">Summary{request ? ` · ${request.label}` : ""}</h2>
        <button
          type="button"
          className="button"
          disabled={!request || current.busy}
          onClick={() => {
            void run();
          }}
        >
          {current.reply ? "Summarize again" : "Summarize"}
        </button>
      </div>
      {current.busy && <Waiting onStop={stop}>Summarizing with the local model…</Waiting>}
      {current.error && (
        <p className="inline-notice" role="alert">
          {current.error}
        </p>
      )}
      {current.reply?.not_found && (
        <p className="muted">No recorded activity in this period to summarize.</p>
      )}
      {current.reply && !current.reply.not_found && (
        <GroundedReplyView reply={current.reply} onOpenReference={onOpenReference} />
      )}
      {!current.reply && !current.busy && !current.error && (
        <p className="muted">
          Summarize what is shown, using the local model. Durations and counts are computed from
          your records; every statement links to the records it is based on.
        </p>
      )}
    </div>
  );
}

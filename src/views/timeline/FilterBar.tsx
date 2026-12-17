import { useEffect, useState } from "react";
import type { SessionSummary } from "../../contracts/records";
import { formatTime } from "../../lib/format";
import { call } from "../../lib/ipc";
import { useAsync } from "../../lib/useAsync";
import { isFiltered, NO_FILTER, type TimelineFilter } from "./filters";

const DEBOUNCE_MS = 250;

/** Search, application, project and session filters. */
export function FilterBar({
  value,
  onChange,
  sessions,
  showDayInSession,
}: {
  value: TimelineFilter;
  onChange: (f: TimelineFilter) => void;
  sessions: readonly SessionSummary[];
  showDayInSession: boolean;
}) {
  const [apps] = useAsync(() => call("get_applications"), []);
  const [projects] = useAsync(() => call("list_projects"), []);
  const [text, setText] = useState(value.text);

  useEffect(() => {
    if (text === value.text) return;
    const id = window.setTimeout(() => {
      onChange({ ...value, text });
    }, DEBOUNCE_MS);
    return () => {
      window.clearTimeout(id);
    };
  }, [text, value, onChange]);

  const sessionLabel = (s: SessionSummary) => {
    const day = showDayInSession
      ? `${new Date(s.started_at).toLocaleDateString(undefined, { month: "short", day: "numeric" })} `
      : "";
    const end = s.ended_at === null ? "now" : formatTime(s.ended_at);
    return `${day}${formatTime(s.started_at)}–${end} (#${String(s.id)})`;
  };
  const selectedSessionMissing =
    value.sessionId !== null && !sessions.some((s) => s.id === value.sessionId);

  return (
    <div className="filter-bar" role="search" aria-label="Filter activity">
      <input
        className="input filter-text"
        type="search"
        aria-label="Search application or window title"
        placeholder="Search application or window title"
        maxLength={200}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
        }}
      />
      <select
        className="input"
        aria-label="Application"
        value={value.appId ?? ""}
        onChange={(e) => {
          onChange({ ...value, appId: e.target.value === "" ? null : e.target.value });
        }}
      >
        <option value="">All applications</option>
        {apps.status === "ok" &&
          [...apps.data]
            .sort((a, b) => a.display_name.localeCompare(b.display_name))
            .map((a) => (
              <option key={a.app_id} value={a.app_id}>
                {a.display_name}
              </option>
            ))}
      </select>
      <select
        className="input"
        aria-label="Project"
        value={value.projectId ?? ""}
        onChange={(e) => {
          onChange({ ...value, projectId: e.target.value === "" ? null : Number(e.target.value) });
        }}
      >
        <option value="">All projects</option>
        {projects.status === "ok" &&
          projects.data.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
      </select>
      <select
        className="input"
        aria-label="Session"
        value={value.sessionId ?? ""}
        onChange={(e) => {
          onChange({ ...value, sessionId: e.target.value === "" ? null : Number(e.target.value) });
        }}
      >
        <option value="">All sessions</option>
        {selectedSessionMissing && (
          <option value={value.sessionId ?? ""}>Session #{value.sessionId}</option>
        )}
        {sessions.map((s) => (
          <option key={s.id} value={s.id}>
            {sessionLabel(s)}
          </option>
        ))}
      </select>
      <button
        type="button"
        className="button"
        disabled={!isFiltered(value) && text === ""}
        onClick={() => {
          setText("");
          onChange(NO_FILTER);
        }}
      >
        Clear
      </button>
    </div>
  );
}

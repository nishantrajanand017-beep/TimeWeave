import { type ReactNode, useState } from "react";
import type { ActivityDetail } from "../contracts/records";
import { colorForApp } from "../lib/appColor";
import {
  displayTitle,
  formatDateTime,
  formatDuration,
  formatEndReason,
  formatTime,
} from "../lib/format";
import { call } from "../lib/ipc";
import { useAsync } from "../lib/useAsync";
import { Icon } from "./Icon";
import { ScreenshotImage } from "./ScreenshotImage";

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </>
  );
}

const unavailable = (text = "Not recorded") => <span className="muted">{text}</span>;

/**
 * Everything stored about one activity. Fields that were not captured are
 * shown as such; nothing is inferred or filled in.
 */
export function ActivityDetailPanel({
  id,
  onSelect,
  onClose,
}: {
  id: number;
  onSelect: (id: number) => void;
  onClose: () => void;
}) {
  const [detail] = useAsync(() => call("get_activity_detail", { id }), [id]);

  return (
    <aside className="detail-panel" aria-label="Activity details">
      <div className="detail-header">
        <h2 className="panel-title">Activity details</h2>
        <button
          type="button"
          className="button button-icon"
          aria-label="Close details"
          onClick={onClose}
        >
          <Icon name="close" />
        </button>
      </div>
      {detail.status === "loading" && <p className="muted">Loading…</p>}
      {detail.status === "error" && (
        <p className="inline-notice" role="alert">
          {detail.error.message}
        </p>
      )}
      {detail.status === "ok" && <DetailBody detail={detail.data} onSelect={onSelect} />}
    </aside>
  );
}

function DetailBody({
  detail,
  onSelect,
}: {
  detail: ActivityDetail;
  onSelect: (id: number) => void;
}) {
  const a = detail.activity;
  const [now] = useState(() => Date.now());
  const s = detail.session;
  return (
    <>
      <p className="detail-app">
        <span className="app-swatch" style={{ background: colorForApp(a.app_id) }} />
        {a.app_name}
      </p>
      <p className="detail-title">{displayTitle(a.title)}</p>

      <dl className="detail-fields">
        <Field label="Started">{formatDateTime(a.started_at)}</Field>
        <Field label="Ended">
          {a.ended_at === null ? unavailable("In progress") : formatDateTime(a.ended_at)}
        </Field>
        <Field label="Duration">
          {formatDuration((a.ended_at ?? now) - a.started_at)}
          {a.ended_at === null && <span className="muted"> so far</span>}
        </Field>
        <Field label="Ended because">{formatEndReason(a.end_reason)}</Field>
        <Field label="Project">{a.project_name ?? unavailable("None")}</Field>
        <Field label="Program">
          {detail.exe_path ? (
            <span className="mono break">{detail.exe_path}</span>
          ) : (
            <>
              <span className="mono">{a.app_id}</span> {unavailable("(path not recorded)")}
            </>
          )}
        </Field>
        <Field label="Session">
          #{s.id} · {formatTime(s.started_at)}–
          {s.ended_at === null ? "now" : formatTime(s.ended_at)}
          <span className="muted">
            {" "}
            · activity {detail.session_index} of {detail.session_count}
          </span>
        </Field>
      </dl>

      <div className="detail-nav" role="group" aria-label="Session navigation">
        <button
          type="button"
          className="button"
          disabled={detail.previous_id === null}
          onClick={() => {
            if (detail.previous_id !== null) onSelect(detail.previous_id);
          }}
        >
          <Icon name="chevronLeft" /> Previous in session
        </button>
        <button
          type="button"
          className="button"
          disabled={detail.next_id === null}
          onClick={() => {
            if (detail.next_id !== null) onSelect(detail.next_id);
          }}
        >
          Next in session <Icon name="chevronRight" />
        </button>
      </div>

      <h3 className="detail-section">Browser pages ({detail.browser_events.length})</h3>
      {detail.browser_events.length === 0 ? (
        <p className="muted">None recorded during this activity.</p>
      ) : (
        <ul className="detail-list">
          {detail.browser_events.map((b) => (
            <li key={b.id}>
              <span className="nowrap muted">{formatTime(b.occurred_at)}</span>{" "}
              <span title={b.url}>{b.title || b.domain}</span>{" "}
              <span className="muted">{b.domain}</span>
            </li>
          ))}
        </ul>
      )}

      <h3 className="detail-section">File changes ({detail.file_events.length})</h3>
      {detail.file_events.length === 0 ? (
        <p className="muted">None in approved folders during this activity.</p>
      ) : (
        <ul className="detail-list">
          {detail.file_events.map((f) => (
            <li key={f.id}>
              <span className="nowrap muted">{formatTime(f.occurred_at)}</span> {f.change}{" "}
              <span className="mono break">{f.path}</span>
            </li>
          ))}
        </ul>
      )}

      <h3 className="detail-section">Screenshots ({detail.screenshots.length})</h3>
      {detail.screenshots.length === 0 ? (
        <p className="muted">None taken during this activity.</p>
      ) : (
        <div className="detail-shots">
          {detail.screenshots.map((shot) => (
            <figure key={shot.id}>
              <ScreenshotImage
                id={shot.id}
                alt={`Screenshot taken at ${formatTime(shot.captured_at)}`}
                className="thumb"
              />
              <figcaption className="muted">{formatTime(shot.captured_at)}</figcaption>
            </figure>
          ))}
        </div>
      )}
    </>
  );
}

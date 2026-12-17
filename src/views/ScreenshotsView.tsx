import { useState } from "react";
import { EmptyState } from "../components/EmptyState";
import { ScreenshotImage } from "../components/ScreenshotImage";
import { TakeScreenshotButton } from "../components/TakeScreenshotButton";
import { ViewHeader } from "../components/ViewHeader";
import type { ScreenshotRecord } from "../contracts/records";
import { displayTitle, formatDateTime } from "../lib/format";
import { call, toCommandError } from "../lib/ipc";
import { useAsync } from "../lib/useAsync";

const PAGE = 60;

/** Screenshots the user took, newest first. Nothing here is automatic. */
export function ScreenshotsView() {
  const [nonce, setNonce] = useState(0);
  const [first] = useAsync(() => call("list_screenshots", { limit: PAGE }), [nonce]);
  const [extra, setExtra] = useState<ScreenshotRecord[]>([]);
  const [hasMore, setHasMore] = useState<boolean | null>(null);
  const [selected, setSelected] = useState<ScreenshotRecord | null>(null);
  const [error, setError] = useState<string | null>(null);

  const items = first.status === "ok" ? [...first.data, ...extra] : [];
  const more = hasMore ?? (first.status === "ok" && first.data.length === PAGE);

  function reload() {
    setExtra([]);
    setHasMore(null);
    setNonce((n) => n + 1);
  }

  async function loadMore() {
    const last = items[items.length - 1];
    if (!last) return;
    try {
      const page = await call("list_screenshots", {
        beforeCapturedAt: last.captured_at,
        beforeId: last.id,
        limit: PAGE,
      });
      setExtra((e) => [...e, ...page]);
      setHasMore(page.length === PAGE);
    } catch (e: unknown) {
      setError(toCommandError(e).message);
    }
  }

  return (
    <section className="view">
      <ViewHeader
        title="Screenshots"
        description="Taken only when you click Take screenshot. Stored on this computer."
        actions={
          <TakeScreenshotButton
            onTaken={(shot) => {
              reload();
              setSelected(shot);
            }}
          />
        }
      />
      {first.status === "loading" && <p className="muted">Loading…</p>}
      {first.status === "error" && (
        <p className="inline-notice" role="alert">
          {first.error.message}
        </p>
      )}
      {error && (
        <p className="inline-notice" role="alert">
          {error}
        </p>
      )}
      {first.status === "ok" && items.length === 0 && (
        <EmptyState title="No screenshots">
          The app never takes screenshots on its own. Use Take screenshot to capture the screen the
          app window is on.
        </EmptyState>
      )}
      {selected && (
        <ScreenshotViewer
          shot={selected}
          onClose={() => {
            setSelected(null);
          }}
          onDeleted={() => {
            setSelected(null);
            reload();
          }}
        />
      )}
      {items.length > 0 && (
        <ul className="shot-grid" aria-label="Saved screenshots">
          {items.map((s) => (
            <li key={s.id}>
              <button
                type="button"
                className="shot-card"
                aria-pressed={selected?.id === s.id}
                onClick={() => {
                  setSelected(s);
                }}
              >
                <ScreenshotImage id={s.id} alt="" className="thumb" />
                <span className="shot-meta">
                  <span>{formatDateTime(s.captured_at)}</span>
                  <span className="muted truncate">{s.app_name ?? "No activity linked"}</span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {more && items.length > 0 && (
        <div className="load-more">
          <button
            type="button"
            className="button"
            onClick={() => {
              void loadMore();
            }}
          >
            Load more
          </button>
        </div>
      )}
    </section>
  );
}

function ScreenshotViewer({
  shot,
  onClose,
  onDeleted,
}: {
  shot: ScreenshotRecord;
  onClose: () => void;
  onDeleted: () => void;
}) {
  const [confirming, setConfirming] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function remove() {
    try {
      await call("delete_screenshot", { id: shot.id });
      onDeleted();
    } catch (e: unknown) {
      setError(toCommandError(e).message);
      setConfirming(false);
    }
  }

  return (
    <div className="panel shot-viewer" aria-label="Screenshot">
      <div className="panel-heading">
        <h2 className="panel-title">{formatDateTime(shot.captured_at)}</h2>
        <div className="view-actions">
          <button
            type="button"
            className="button button-danger"
            onClick={() => {
              setConfirming(true);
            }}
          >
            Delete
          </button>
          <button type="button" className="button" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
      {confirming && (
        <div className="confirm-box" role="alertdialog" aria-label="Confirm deletion">
          <p>
            Permanently delete this screenshot? The image file is removed and cannot be recovered.
          </p>
          <div className="view-actions">
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                void remove();
              }}
            >
              Delete screenshot
            </button>
            <button
              type="button"
              className="button"
              onClick={() => {
                setConfirming(false);
              }}
            >
              Cancel
            </button>
          </div>
        </div>
      )}
      {error && (
        <p className="inline-notice" role="alert">
          {error}
        </p>
      )}
      <p className="muted">
        {shot.width} × {shot.height}
        {shot.app_name
          ? ` · during ${shot.app_name}: ${displayTitle(shot.title ?? "")}`
          : " · not linked to an activity (recording was off)"}
      </p>
      <ScreenshotImage
        id={shot.id}
        alt={`Screenshot taken ${formatDateTime(shot.captured_at)}`}
        className="shot-full"
      />
    </div>
  );
}

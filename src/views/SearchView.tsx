import { type SubmitEvent, useState } from "react";
import { ActivityDetailPanel } from "../components/ActivityDetailPanel";
import { EmptyState } from "../components/EmptyState";
import { ViewHeader } from "../components/ViewHeader";
import type { ActivityCursor, ActivityRecord, SearchHit, SemanticUse } from "../contracts/records";
import { colorForApp } from "../lib/appColor";
import { addDays } from "../lib/date";
import { displayTitle, formatDateTime, formatDuration } from "../lib/format";
import { call, toCommandError } from "../lib/ipc";
import { fromInputDate, toInputDate } from "../lib/ranges";
import { useAsync } from "../lib/useAsync";

const MAX_QUERY_CHARS = 200;
const PAGE = 50;
const HYBRID_LIMIT = 100;

interface Submitted {
  text: string;
  appId: string | null;
  projectId: number | null;
  from: string;
  to: string;
}

interface Results {
  items: ActivityRecord[];
  cursor: ActivityCursor | null;
  /** Set for word searches (keywords + meaning). */
  hits: Map<number, SearchHit> | null;
  semantic: SemanticUse | null;
  notice: string | null;
}

function matchLabel(hit: SearchHit): string {
  if (hit.keyword && hit.similarity !== null) return "Words + meaning";
  return hit.keyword ? "Words" : "Meaning";
}

/** Inclusive local dates → [start, end) in ms, or nulls for all time. */
function dateRange(from: string, to: string): [number | null, number | null] | string {
  const f = from ? fromInputDate(from) : null;
  const t = to ? fromInputDate(to) : null;
  if (!f && !t) return [null, null];
  const start = f ?? new Date(2000, 0, 1);
  const end = t ? addDays(t, 1) : addDays(new Date(), 1);
  if (end <= start) return "The end date is before the start date.";
  return [start.getTime(), end.getTime()];
}

/**
 * Search over application names, window titles and page titles. Typed words
 * are matched literally and, when local AI is on, by meaning; filter-only
 * searches list matching activity newest first, one page at a time.
 */
export function SearchView() {
  const [draft, setDraft] = useState<Submitted>({
    text: "",
    appId: null,
    projectId: null,
    from: "",
    to: "",
  });
  const [submitted, setSubmitted] = useState<Submitted | null>(null);
  const [results, setResults] = useState<Results | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [apps] = useAsync(() => call("get_applications"), []);
  const [projects] = useAsync(() => call("list_projects"), []);
  const [ai] = useAsync(() => call("get_ai_status"), []);
  const aiOn = ai.status === "ok" && ai.data.settings.enabled;
  const [now, setNow] = useState(() => Date.now());

  async function run(query: Submitted, after: ActivityCursor | null) {
    const range = dateRange(query.from, query.to);
    if (typeof range === "string") {
      setError(range);
      return;
    }
    setBusy(true);
    setError(null);
    const text = query.text.trim();
    try {
      if (aiOn && text !== "" && after === null) {
        const r = await call("search_hybrid", {
          query: {
            text,
            filter: {
              start: range[0],
              end: range[1],
              app_id: query.appId,
              project_id: query.projectId,
              session_id: null,
              text: null,
            },
            limit: HYBRID_LIMIT,
          },
        });
        setResults({
          items: r.hits.map((h) => h.activity),
          cursor: null,
          hits: new Map(r.hits.map((h) => [h.activity.id, h])),
          semantic: r.semantic,
          notice: r.notice,
        });
        setSubmitted(query);
        setNow(Date.now());
        return;
      }
      const page = await call("query_activities", {
        filter: {
          start: range[0],
          end: range[1],
          app_id: query.appId,
          project_id: query.projectId,
          session_id: null,
          text: query.text.trim() === "" ? null : query.text.trim(),
        },
        order: "newest",
        after,
        limit: PAGE,
      });
      setResults((r) => ({
        items: after && r ? [...r.items, ...page.items] : page.items,
        cursor: page.next_cursor,
        hits: null,
        semantic: null,
        notice: null,
      }));
      setSubmitted(query);
      setNow(Date.now());
    } catch (e: unknown) {
      setError(toCommandError(e).message);
    } finally {
      setBusy(false);
    }
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault();
    setSelectedId(null);
    void run(draft, null);
  }

  const canSearch =
    draft.text.trim() !== "" ||
    draft.appId !== null ||
    draft.projectId !== null ||
    draft.from !== "" ||
    draft.to !== "";

  return (
    <section className="view">
      <ViewHeader
        title="Search"
        description="Find recorded activity by application name, window title or page title. With local AI on, results also match by meaning."
      />
      <form
        className="search-form filter-bar"
        role="search"
        onSubmit={(e) => {
          submit(e);
        }}
      >
        <input
          className="input filter-text"
          type="search"
          aria-label="Search activity"
          placeholder={
            aiOn ? "Words or meaning, e.g. budget planning" : "Application or window title"
          }
          maxLength={MAX_QUERY_CHARS}
          value={draft.text}
          onChange={(e) => {
            setDraft({ ...draft, text: e.target.value });
          }}
        />
        <select
          className="input"
          aria-label="Application"
          value={draft.appId ?? ""}
          onChange={(e) => {
            setDraft({ ...draft, appId: e.target.value === "" ? null : e.target.value });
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
          value={draft.projectId ?? ""}
          onChange={(e) => {
            setDraft({
              ...draft,
              projectId: e.target.value === "" ? null : Number(e.target.value),
            });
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
        <input
          className="input input-date"
          type="date"
          aria-label="From date"
          max={toInputDate(new Date())}
          value={draft.from}
          onChange={(e) => {
            setDraft({ ...draft, from: e.target.value });
          }}
        />
        <input
          className="input input-date"
          type="date"
          aria-label="To date"
          max={toInputDate(new Date())}
          value={draft.to}
          onChange={(e) => {
            setDraft({ ...draft, to: e.target.value });
          }}
        />
        <button type="submit" className="button button-primary" disabled={!canSearch || busy}>
          Search
        </button>
      </form>

      {error && (
        <p className="inline-notice" role="alert">
          {error}
        </p>
      )}

      <div className="timeline-layout" data-detail={selectedId !== null || undefined}>
        <div className="timeline-main">
          {results === null && !error && (
            <EmptyState title="Search your recorded activity">
              Enter part of an application name or window title, or pick a filter. Only activity
              stored on this computer is searched.
            </EmptyState>
          )}
          {results?.notice && (
            <p className="inline-notice" role="status">
              {results.notice}
            </p>
          )}
          {results !== null && results.hits === null && submitted?.text.trim() && !aiOn && (
            <p className="muted search-mode">
              Matching words only. Turn on local AI in Settings to also find activity by meaning.
            </p>
          )}
          {results?.hits && results.items.length >= HYBRID_LIMIT && (
            <p className="muted search-mode">
              Showing the {HYBRID_LIMIT} best matches. Narrow the dates or filters to see others.
            </p>
          )}
          {results !== null && results.items.length === 0 && (
            <EmptyState title="No results">No recorded activity matches this search.</EmptyState>
          )}
          {results !== null && results.items.length > 0 && (
            <div className="panel">
              <h2 className="panel-title">
                Results{" "}
                <span className="muted">
                  ({results.items.length}
                  {results.cursor ? "+" : ""})
                </span>
              </h2>
              <table className="table activity-table" aria-label="Search results">
                <thead>
                  <tr>
                    <th scope="col">Started</th>
                    <th scope="col">Application</th>
                    <th scope="col">Window</th>
                    <th scope="col">Project</th>
                    <th scope="col">Duration</th>
                    {results.hits && <th scope="col">Match</th>}
                  </tr>
                </thead>
                <tbody>
                  {results.items.map((a) => (
                    <tr
                      key={a.id}
                      className="activity-row"
                      tabIndex={0}
                      aria-selected={a.id === selectedId}
                      onClick={() => {
                        setSelectedId(a.id);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") setSelectedId(a.id);
                      }}
                    >
                      <td className="nowrap">{formatDateTime(a.started_at)}</td>
                      <td className="nowrap">
                        <span
                          className="app-swatch"
                          style={{ background: colorForApp(a.app_id) }}
                        />
                        {a.app_name}
                      </td>
                      <td className="truncate" title={a.title}>
                        {displayTitle(a.title)}
                      </td>
                      <td className="muted nowrap">{a.project_name ?? ""}</td>
                      <td className="nowrap">
                        {formatDuration((a.ended_at ?? now) - a.started_at)}
                      </td>
                      {results.hits && <MatchCell hit={results.hits.get(a.id)} />}
                    </tr>
                  ))}
                </tbody>
              </table>
              {results.cursor && submitted && (
                <div className="load-more">
                  <button
                    type="button"
                    className="button"
                    disabled={busy}
                    onClick={() => {
                      void run(submitted, results.cursor);
                    }}
                  >
                    Load more
                  </button>
                </div>
              )}
            </div>
          )}
        </div>
        {selectedId !== null && (
          <ActivityDetailPanel
            id={selectedId}
            onSelect={setSelectedId}
            onClose={() => {
              setSelectedId(null);
            }}
          />
        )}
      </div>
    </section>
  );
}

function MatchCell({ hit }: { hit: SearchHit | undefined }) {
  if (!hit) return <td />;
  const detail =
    hit.similarity !== null
      ? `Similar in meaning (${hit.similarity.toFixed(2)})${hit.matched_text ? `: ${hit.matched_text}` : ""}`
      : "Contains the words searched for";
  return (
    <td className="nowrap">
      <span className="match-tag" data-kind={hit.keyword ? "words" : "meaning"} title={detail}>
        {matchLabel(hit)}
      </span>
    </td>
  );
}

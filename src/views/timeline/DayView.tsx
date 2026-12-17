import { type ReactNode, useState } from "react";
import type {
  ActivityCursor,
  ActivityRecord,
  BrowserEventRecord,
  FileEventRecord,
  GitEventRecord,
  ScreenshotRecord,
  SessionSummary,
} from "../../contracts/records";
import { EmptyState } from "../../components/EmptyState";
import { colorForApp } from "../../lib/appColor";
import { dayFraction, formatHour } from "../../lib/date";
import { displayTitle, formatDuration, formatEndReason, formatTime } from "../../lib/format";
import { call, toCommandError } from "../../lib/ipc";
import type { TimeRange } from "../../lib/ranges";
import { gapLabel, groupSessions, type Section } from "../../lib/sessions";
import { useAsync } from "../../lib/useAsync";
import { isFiltered, type TimelineFilter, toQuery } from "./filters";

export const DAY_PAGE = 500;
const EVENT_LIMIT = 1_000;
const HOURS = Array.from({ length: 24 }, (_, h) => h).filter((h) => h % 3 === 0);

interface DayData {
  activities: ActivityRecord[];
  cursor: ActivityCursor | null;
  browser: BrowserEventRecord[];
  files: FileEventRecord[];
  git: GitEventRecord[];
  screenshots: ScreenshotRecord[];
}

async function loadDay(range: TimeRange, filter: TimelineFilter): Promise<DayData> {
  const start = range.start.getTime();
  const end = range.end.getTime();
  const [page, browser, files, git, shots] = await Promise.all([
    call("query_activities", {
      filter: toQuery(filter, start, end),
      order: "oldest",
      after: null,
      limit: DAY_PAGE,
    }),
    call("get_browser_events", { start, end, limit: EVENT_LIMIT }),
    call("get_file_events", { start, end, limit: EVENT_LIMIT }),
    call("get_git_events", { limit: EVENT_LIMIT }),
    call("list_screenshots", {
      beforeCapturedAt: end,
      beforeId: Number.MAX_SAFE_INTEGER,
      limit: 200,
    }),
  ]);
  return {
    activities: page.items,
    cursor: page.next_cursor,
    browser,
    files,
    git: git.filter((g) => {
      const at = g.committed_at ?? g.observed_at;
      return g.kind === "commit" && at >= start && at < end;
    }),
    screenshots: shots.filter((s) => s.captured_at >= start),
  };
}

export function DayView({
  range,
  filter,
  sessions,
  now,
  refresh,
  recording,
  selectedId,
  onSelect,
}: {
  range: TimeRange;
  filter: TimelineFilter;
  sessions: readonly SessionSummary[];
  now: number;
  refresh: string;
  recording: boolean;
  selectedId: number | null;
  onSelect: (id: number) => void;
}) {
  const [data] = useAsync(() => loadDay(range, filter), [range.start.getTime(), filter, refresh]);
  // Pages added with "Load more" belong to one first page; a new first page
  // (other day, filter or refresh) starts over.
  const [loadedMore, setMore] = useState<{
    base: DayData;
    items: ActivityRecord[];
    cursor: ActivityCursor | null;
    error: string | null;
  } | null>(null);

  if (data.status === "loading") return <p className="muted">Loading…</p>;
  if (data.status === "error") {
    return (
      <p className="inline-notice" role="alert">
        {data.error.message}
      </p>
    );
  }

  const base = data.data;
  const more =
    loadedMore?.base === base
      ? loadedMore
      : { base, items: [] as ActivityRecord[], cursor: base.cursor, error: null };
  const moreError = more.error;
  const activities = [...base.activities, ...more.items];
  const start = range.start.getTime();
  const end = range.end.getTime();
  const isToday = now >= start && now < end;
  const pos = (ms: number) =>
    dayFraction(range.start, new Date(Math.min(Math.max(ms, start), end))) * 100;

  async function loadMore() {
    if (!more.cursor) return;
    try {
      const page = await call("query_activities", {
        filter: toQuery(filter, start, end),
        order: "oldest",
        after: more.cursor,
        limit: DAY_PAGE,
      });
      setMore({
        base,
        items: [...more.items, ...page.items],
        cursor: page.next_cursor,
        error: null,
      });
    } catch (e: unknown) {
      setMore({ ...more, error: toCommandError(e).message });
    }
  }

  const lanes: { id: string; label: string; marks: ReactNode[] }[] = [
    {
      id: "applications",
      label: "Applications",
      marks: activities.map((a) => {
        const left = pos(a.started_at);
        const width = Math.max(0.15, pos(a.ended_at ?? now) - left);
        return (
          <button
            key={a.id}
            type="button"
            className="timeline-block"
            data-selected={a.id === selectedId || undefined}
            style={{ left: `${left}%`, width: `${width}%`, background: colorForApp(a.app_id) }}
            title={`${formatTime(a.started_at)} ${a.app_name}: ${displayTitle(a.title)}`}
            aria-label={`${a.app_name}, ${formatTime(a.started_at)}`}
            onClick={() => {
              onSelect(a.id);
            }}
          />
        );
      }),
    },
    {
      id: "browser",
      label: "Browser",
      marks: data.data.browser.map((b) => (
        <span
          key={b.id}
          className="timeline-tick"
          style={{ left: `${pos(b.occurred_at)}%` }}
          title={`${formatTime(b.occurred_at)} ${b.title || b.domain} (${b.domain})`}
        />
      )),
    },
    {
      id: "files",
      label: "Files",
      marks: data.data.files.map((f) => (
        <span
          key={f.id}
          className="timeline-tick"
          style={{ left: `${pos(f.occurred_at)}%` }}
          title={`${formatTime(f.occurred_at)} ${f.change}: ${f.path}`}
        />
      )),
    },
    {
      id: "git",
      label: "Git",
      marks: data.data.git.map((g) => (
        <span
          key={g.id}
          className="timeline-tick"
          style={{ left: `${pos(g.committed_at ?? g.observed_at)}%` }}
          title={`${g.project_name}: ${g.summary ?? ""}`}
        />
      )),
    },
    {
      id: "screenshots",
      label: "Screenshots",
      marks: data.data.screenshots.map((s) => (
        <span
          key={s.id}
          className="timeline-tick timeline-tick-shot"
          style={{ left: `${pos(s.captured_at)}%` }}
          title={`Screenshot ${formatTime(s.captured_at)}`}
        />
      )),
    },
  ];

  return (
    <>
      <div className="timeline" role="table" aria-label="Day timeline">
        <div className="timeline-ruler" role="row">
          <div className="timeline-lane-label" role="columnheader" />
          <div className="timeline-track" role="columnheader" aria-label="Hours of the day">
            {HOURS.map((h) => (
              <span key={h} className="timeline-hour" style={{ left: `${(h / 24) * 100}%` }}>
                {formatHour(h)}
              </span>
            ))}
          </div>
        </div>
        {lanes.map((lane) => (
          <div key={lane.id} className="timeline-row" role="row">
            <div className="timeline-lane-label" role="rowheader">
              {lane.label}
            </div>
            <div className="timeline-track timeline-grid" role="cell">
              {lane.marks}
              {isToday && (
                <span
                  className="timeline-now"
                  style={{ left: `${pos(now)}%` }}
                  aria-hidden="true"
                />
              )}
            </div>
          </div>
        ))}
      </div>

      {activities.length === 0 ? (
        isFiltered(filter) ? (
          <EmptyState title="No matching activity">
            Nothing recorded on this day matches the filters.
          </EmptyState>
        ) : (
          <EmptyState title="No activity recorded for this day">
            {recording
              ? "Recording is on. Switch between applications and they will appear here."
              : "Nothing is recorded unless you start recording."}
          </EmptyState>
        )
      ) : (
        <SessionList
          sections={groupSessions(activities, sessions, now)}
          total={activities.length}
          now={now}
          selectedId={selectedId}
          onSelect={onSelect}
        />
      )}
      {more.cursor && (
        <div className="load-more">
          <span className="muted">Showing the first {activities.length} activities.</span>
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
      {moreError && (
        <p className="inline-notice" role="alert">
          {moreError}
        </p>
      )}
    </>
  );
}

function SessionList({
  sections,
  total,
  now,
  selectedId,
  onSelect,
}: {
  sections: Section[];
  total: number;
  now: number;
  selectedId: number | null;
  onSelect: (id: number) => void;
}) {
  return (
    <div className="panel">
      <h2 className="panel-title">
        Activity <span className="muted">({total})</span>
      </h2>
      <table className="table activity-table">
        <thead>
          <tr>
            <th scope="col">Time</th>
            <th scope="col">Application</th>
            <th scope="col">Window</th>
            <th scope="col">Project</th>
            <th scope="col">Duration</th>
            <th scope="col">Ended</th>
          </tr>
        </thead>
        {sections.map((section) =>
          section.kind === "between" || !section.group ? (
            <tbody key={`b${String(section.start)}`}>
              <tr className="gap-row gap-between">
                <td className="nowrap">{formatTime(section.start)}</td>
                <td colSpan={5}>No recording · {formatDuration(section.end - section.start)}</td>
              </tr>
            </tbody>
          ) : (
            <tbody key={`s${String(section.group.sessionId)}-${String(section.start)}`}>
              <tr className="session-row">
                <th colSpan={6} scope="rowgroup">
                  Session #{section.group.sessionId} · {formatTime(section.start)}–
                  {section.group.session?.ended_at === null || !section.group.session
                    ? formatTime(section.end)
                    : formatTime(section.group.session.ended_at)}
                  {section.group.session && (
                    <span className="muted">
                      {" "}
                      · {formatDuration(section.group.session.active_ms)} active ·{" "}
                      {section.group.session.activity_count} activities
                      {section.group.session.end_reason &&
                        ` · ${formatEndReason(section.group.session.end_reason)}`}
                    </span>
                  )}
                </th>
              </tr>
              {section.group.items.map((item) =>
                item.kind === "gap" ? (
                  <tr key={`g${String(item.start)}`} className="gap-row">
                    <td className="nowrap">{formatTime(item.start)}</td>
                    <td colSpan={5}>
                      {gapLabel(item.reason)} · {formatDuration(item.end - item.start)}
                    </td>
                  </tr>
                ) : (
                  <tr
                    key={item.activity.id}
                    className="activity-row"
                    tabIndex={0}
                    aria-selected={item.activity.id === selectedId}
                    onClick={() => {
                      onSelect(item.activity.id);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        onSelect(item.activity.id);
                      }
                    }}
                  >
                    <td className="nowrap">{formatTime(item.activity.started_at)}</td>
                    <td className="nowrap">
                      <span
                        className="app-swatch"
                        style={{ background: colorForApp(item.activity.app_id) }}
                      />
                      {item.activity.app_name}
                    </td>
                    <td className="truncate" title={item.activity.title}>
                      {displayTitle(item.activity.title)}
                    </td>
                    <td className="muted nowrap">{item.activity.project_name ?? ""}</td>
                    <td className="nowrap">
                      {formatDuration((item.activity.ended_at ?? now) - item.activity.started_at)}
                    </td>
                    <td className="muted nowrap">{formatEndReason(item.activity.end_reason)}</td>
                  </tr>
                ),
              )}
            </tbody>
          ),
        )}
      </table>
    </div>
  );
}

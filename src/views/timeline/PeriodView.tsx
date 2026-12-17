import type { ActivityBucket, SessionSummary } from "../../contracts/records";
import { EmptyState } from "../../components/EmptyState";
import { colorForApp } from "../../lib/appColor";
import { formatHour, isSameDay } from "../../lib/date";
import { formatDuration, formatEndReason, formatTime } from "../../lib/format";
import { call } from "../../lib/ipc";
import { dayEdges, hourEdges, monthGrid, type TimeRange } from "../../lib/ranges";
import { useAsync } from "../../lib/useAsync";
import { isFiltered, type TimelineFilter, toQuery } from "./filters";

const HOURS = Array.from({ length: 24 }, (_, h) => h).filter((h) => h % 3 === 0);

function dayKey(d: Date): string {
  return `${String(d.getFullYear())}-${String(d.getMonth())}-${String(d.getDate())}`;
}

function topApp(bucket: ActivityBucket | undefined) {
  return bucket?.top_apps[0];
}

/** Week view: one row per day, one cell per hour, colored by the main app. */
export function WeekView({
  range,
  filter,
  refresh,
  now,
  onOpenDay,
}: {
  range: TimeRange;
  filter: TimelineFilter;
  refresh: string;
  now: Date;
  onOpenDay: (d: Date) => void;
}) {
  const edges = hourEdges(range);
  const [buckets] = useAsync(
    () =>
      call("get_activity_buckets", {
        boundaries: edges.map((e) => e.getTime()),
        filter: toQuery(filter, null, null),
      }),
    [range.start.getTime(), filter, refresh],
  );
  const days = dayEdges(range).slice(0, -1);

  if (buckets.status === "loading") return <p className="muted">Loading…</p>;
  if (buckets.status === "error") {
    return (
      <p className="inline-notice" role="alert">
        {buckets.error.message}
      </p>
    );
  }
  const byDay = new Map<string, ActivityBucket[]>();
  for (const b of buckets.data) {
    const key = dayKey(new Date(b.start));
    byDay.set(key, [...(byDay.get(key) ?? []), b]);
  }
  const total = buckets.data.reduce((sum, b) => sum + b.active_ms, 0);

  return (
    <>
      <div className="timeline week-grid" role="table" aria-label="Week overview">
        <div className="timeline-ruler" role="row">
          <div className="timeline-lane-label" role="columnheader" />
          <div className="timeline-track" role="columnheader" aria-label="Hours of the day">
            {HOURS.map((h) => (
              <span key={h} className="timeline-hour" style={{ left: `${(h / 24) * 100}%` }}>
                {formatHour(h)}
              </span>
            ))}
          </div>
          <div className="week-total" role="columnheader">
            Active
          </div>
        </div>
        {days.map((day) => {
          const list = byDay.get(dayKey(day)) ?? [];
          const dayStart = day.getTime();
          const dayLen = list.reduce((m, b) => Math.max(m, b.end), dayStart + 1) - dayStart;
          const active = list.reduce((sum, b) => sum + b.active_ms, 0);
          const label = day.toLocaleDateString(undefined, {
            weekday: "short",
            month: "short",
            day: "numeric",
          });
          return (
            <div key={dayStart} className="timeline-row" role="row">
              <div className="timeline-lane-label" role="rowheader">
                <button
                  type="button"
                  className="link-button"
                  data-today={isSameDay(day, now) || undefined}
                  onClick={() => {
                    onOpenDay(day);
                  }}
                >
                  {label}
                </button>
              </div>
              <div className="timeline-track timeline-grid" role="cell">
                {list
                  .filter((b) => b.active_ms > 0)
                  .map((b) => {
                    const app = topApp(b);
                    const share = Math.min(1, b.active_ms / (b.end - b.start));
                    return (
                      <span
                        key={b.start}
                        className="week-cell"
                        style={{
                          left: `${String(((b.start - dayStart) / dayLen) * 100)}%`,
                          width: `${String(((b.end - b.start) / dayLen) * 100)}%`,
                          background: app ? colorForApp(app.app_id) : undefined,
                          opacity: 0.25 + 0.75 * share,
                        }}
                        title={`${formatTime(b.start)}: ${formatDuration(b.active_ms)} active${
                          b.top_apps.length > 0
                            ? ` — ${b.top_apps.map((a) => `${a.app_name} ${formatDuration(a.active_ms)}`).join(", ")}`
                            : ""
                        }`}
                      />
                    );
                  })}
              </div>
              <div className="week-total muted" role="cell">
                {active > 0 ? formatDuration(active) : ""}
              </div>
            </div>
          );
        })}
      </div>
      {total === 0 && <NoActivity filter={filter} period="week" />}
    </>
  );
}

/** Month view: calendar of days with active time and main applications. */
export function MonthView({
  range,
  filter,
  refresh,
  now,
  onOpenDay,
}: {
  range: TimeRange;
  filter: TimelineFilter;
  refresh: string;
  now: Date;
  onOpenDay: (d: Date) => void;
}) {
  const edges = dayEdges(range);
  const [buckets] = useAsync(
    () =>
      call("get_activity_buckets", {
        boundaries: edges.map((e) => e.getTime()),
        filter: toQuery(filter, null, null),
      }),
    [range.start.getTime(), filter, refresh],
  );
  if (buckets.status === "loading") return <p className="muted">Loading…</p>;
  if (buckets.status === "error") {
    return (
      <p className="inline-notice" role="alert">
        {buckets.error.message}
      </p>
    );
  }
  const byDay = new Map(buckets.data.map((b) => [dayKey(new Date(b.start)), b]));
  const weeks = monthGrid(range.start);
  const month = range.start.getMonth();
  const total = buckets.data.reduce((sum, b) => sum + b.active_ms, 0);
  const weekdays = (weeks[0] ?? []).map((d) =>
    d.toLocaleDateString(undefined, { weekday: "short" }),
  );

  return (
    <>
      <table className="month-grid" aria-label="Month overview">
        <thead>
          <tr>
            {weekdays.map((w) => (
              <th key={w} scope="col">
                {w}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {weeks.map((week) => (
            <tr key={week[0]?.getTime()}>
              {week.map((day) => {
                const inMonth = day.getMonth() === month;
                const bucket = inMonth ? byDay.get(dayKey(day)) : undefined;
                const future = day > now;
                return (
                  <td key={day.getTime()} data-outside={!inMonth || undefined}>
                    {inMonth && (
                      <button
                        type="button"
                        className="month-day"
                        data-today={isSameDay(day, now) || undefined}
                        disabled={future}
                        aria-label={`${day.toLocaleDateString(undefined, { dateStyle: "full" })}${
                          bucket && bucket.active_ms > 0
                            ? `, ${formatDuration(bucket.active_ms)} active`
                            : ", no activity"
                        }`}
                        onClick={() => {
                          onOpenDay(day);
                        }}
                      >
                        <span className="month-date">{day.getDate()}</span>
                        {bucket && bucket.active_ms > 0 && (
                          <>
                            <span className="month-active">{formatDuration(bucket.active_ms)}</span>
                            <span className="month-apps">
                              {bucket.top_apps.map((a) => (
                                <span key={a.app_id} className="month-app">
                                  <span
                                    className="app-swatch"
                                    style={{ background: colorForApp(a.app_id) }}
                                  />
                                  {a.app_name}
                                </span>
                              ))}
                            </span>
                          </>
                        )}
                      </button>
                    )}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
      {total === 0 && <NoActivity filter={filter} period="month" />}
    </>
  );
}

function NoActivity({ filter, period }: { filter: TimelineFilter; period: string }) {
  return isFiltered(filter) ? (
    <EmptyState title="No matching activity">
      Nothing recorded this {period} matches the filters.
    </EmptyState>
  ) : (
    <EmptyState title={`No activity recorded this ${period}`}>
      Nothing is recorded unless you start recording.
    </EmptyState>
  );
}

/** Sessions in the period; selecting one opens its day filtered to it. */
export function SessionTable({
  sessions,
  now,
  onOpen,
}: {
  sessions: readonly SessionSummary[];
  now: number;
  onOpen: (s: SessionSummary) => void;
}) {
  if (sessions.length === 0) return null;
  return (
    <div className="panel">
      <h2 className="panel-title">
        Sessions <span className="muted">({sessions.length})</span>
      </h2>
      <table className="table">
        <thead>
          <tr>
            <th scope="col">Started</th>
            <th scope="col">Ended</th>
            <th scope="col">Active</th>
            <th scope="col">Activities</th>
            <th scope="col">Ended because</th>
          </tr>
        </thead>
        <tbody>
          {[...sessions].reverse().map((s) => (
            <tr
              key={s.id}
              className="activity-row"
              tabIndex={0}
              onClick={() => {
                onOpen(s);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") onOpen(s);
              }}
            >
              <td className="nowrap">
                {new Date(s.started_at).toLocaleDateString(undefined, {
                  weekday: "short",
                  month: "short",
                  day: "numeric",
                })}{" "}
                {formatTime(s.started_at)}
              </td>
              <td className="nowrap">
                {s.ended_at === null ? "In progress" : formatTime(s.ended_at)}
              </td>
              <td className="nowrap">{formatDuration(s.active_ms)}</td>
              <td>{s.activity_count}</td>
              <td className="muted">
                {s.ended_at === null && s.end_reason === null
                  ? `Running ${formatDuration(now - s.started_at)}`
                  : formatEndReason(s.end_reason)}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

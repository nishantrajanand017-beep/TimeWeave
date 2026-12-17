import { type MouseEvent, type ReactNode, useCallback, useState } from "react";
import type { TimelineTarget } from "../app/navigation";
import { EmptyState } from "../components/EmptyState";
import { ViewHeader } from "../components/ViewHeader";
import type { AnalyticsReport, SessionBin } from "../contracts/records";
import {
  defaultGrouping,
  type Grouping,
  groupDays,
  groupLabel,
  heatmap,
  percentChange,
  PRESETS,
  type PresetId,
  presetRange,
  previousRange,
  share,
} from "../lib/analytics";
import { colorForApp } from "../lib/appColor";
import { addDays, formatHour, startOfDay } from "../lib/date";
import { formatDateTime, formatDuration } from "../lib/format";
import { call } from "../lib/ipc";
import { dayEdges, fromInputDate, type TimeRange, toInputDate } from "../lib/ranges";
import { useAsync } from "../lib/useAsync";
import { NO_FILTER, type TimelineFilter, toQuery } from "./timeline/filters";

const MAX_DAYS = 366;
const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const TOP = 10;

type Open = (t: Omit<TimelineTarget, "nonce">) => void;

interface Tip {
  x: number;
  y: number;
  text: string;
}

/** One tooltip for the whole view, following the pointer or focus. */
function useTooltip() {
  const [tip, setTip] = useState<Tip | null>(null);
  const bind = useCallback(
    (text: string) => ({
      "aria-label": text,
      onMouseMove: (e: MouseEvent) => {
        setTip({ x: e.clientX, y: e.clientY, text });
      },
      onMouseLeave: () => {
        setTip(null);
      },
      onFocus: (e: { currentTarget: Element }) => {
        const r = e.currentTarget.getBoundingClientRect();
        setTip({ x: r.left + r.width / 2, y: r.top, text });
      },
      onBlur: () => {
        setTip(null);
      },
    }),
    [],
  );
  const node = tip ? (
    <div className="chart-tooltip" role="tooltip" style={{ left: tip.x + 12, top: tip.y + 12 }}>
      {tip.text}
    </div>
  ) : null;
  return { bind, node };
}

function rangeDays(range: TimeRange): number[] {
  return dayEdges(range).map((d) => d.getTime());
}

async function load(range: TimeRange, filter: TimelineFilter) {
  const query = toQuery(filter, null, null);
  const prev = previousRange(range);
  const [current, previous] = await Promise.all([
    call("get_analytics", { dayEdges: rangeDays(range), filter: query }),
    call("get_analytics", { dayEdges: rangeDays(prev), filter: query }),
  ]);
  return { current, previous };
}

/**
 * Usage analytics computed by the backend from stored activity. Every chart
 * opens the matching activity on the timeline when clicked.
 */
export function AnalyticsView({ onOpenTimeline }: { onOpenTimeline: Open }) {
  const [preset, setPreset] = useState<PresetId>("7d");
  const [custom, setCustom] = useState(() => {
    const r = presetRange("30d", new Date());
    return { from: toInputDate(r.start), to: toInputDate(addDays(r.end, -1)) };
  });
  const [filter, setFilter] = useState<TimelineFilter>(NO_FILTER);
  const [grouping, setGrouping] = useState<Grouping | null>(null);
  const [apps] = useAsync(() => call("get_applications"), []);
  const [projects] = useAsync(() => call("list_projects"), []);

  let range: TimeRange | string;
  if (preset === "custom") {
    const from = fromInputDate(custom.from);
    const to = fromInputDate(custom.to);
    if (!from || !to) range = "Choose a start and end date.";
    else if (to < from) range = "The end date is before the start date.";
    else if (dayEdges({ start: from, end: addDays(to, 1) }).length - 1 > MAX_DAYS)
      range = `Choose at most ${String(MAX_DAYS)} days.`;
    else range = { start: from, end: addDays(to, 1) };
  } else {
    range = presetRange(preset, new Date());
  }
  const rangeKey =
    typeof range === "string"
      ? range
      : `${String(range.start.getTime())}-${String(range.end.getTime())}`;
  const [data] = useAsync(
    () => (typeof range === "string" ? Promise.reject(new Error(range)) : load(range, filter)),
    [rangeKey, filter],
  );
  const group = grouping ?? (typeof range === "string" ? "day" : defaultGrouping(range));
  const tip = useTooltip();

  return (
    <section className="view analytics" aria-labelledby="analytics-title">
      <ViewHeader
        title="Analytics"
        description="Measured from activity stored on this computer. Idle time is not counted as use."
      />
      <h2 id="analytics-title" className="visually-hidden">
        Analytics
      </h2>
      <div className="filter-bar" role="group" aria-label="Analytics range and filters">
        <div className="segmented" role="group" aria-label="Range">
          {PRESETS.map((p) => (
            <button
              key={p.id}
              type="button"
              className="button"
              aria-pressed={preset === p.id}
              onClick={() => {
                setPreset(p.id);
                setGrouping(null);
              }}
            >
              {p.label}
            </button>
          ))}
          <button
            type="button"
            className="button"
            aria-pressed={preset === "custom"}
            onClick={() => {
              setPreset("custom");
              setGrouping(null);
            }}
          >
            Custom
          </button>
        </div>
        {preset === "custom" && (
          <>
            <input
              className="input input-date"
              type="date"
              aria-label="From date"
              max={toInputDate(new Date())}
              value={custom.from}
              onChange={(e) => {
                setCustom({ ...custom, from: e.target.value });
              }}
            />
            <input
              className="input input-date"
              type="date"
              aria-label="To date"
              max={toInputDate(new Date())}
              value={custom.to}
              onChange={(e) => {
                setCustom({ ...custom, to: e.target.value });
              }}
            />
          </>
        )}
        <select
          className="input"
          aria-label="Application"
          value={filter.appId ?? ""}
          onChange={(e) => {
            setFilter({ ...filter, appId: e.target.value === "" ? null : e.target.value });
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
          value={filter.projectId ?? ""}
          onChange={(e) => {
            setFilter({
              ...filter,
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
      </div>

      {data.status === "loading" && <p className="muted">Loading…</p>}
      {data.status === "error" && (
        <p className="inline-notice" role="alert">
          {data.error.message}
        </p>
      )}
      {data.status === "ok" && typeof range !== "string" && (
        <Report
          current={data.data.current}
          previous={data.data.previous}
          range={range}
          grouping={group}
          onGrouping={setGrouping}
          filter={filter}
          open={onOpenTimeline}
          bind={tip.bind}
        />
      )}
      {tip.node}
    </section>
  );
}

type Bind = ReturnType<typeof useTooltip>["bind"];

function Panel({
  title,
  note,
  children,
}: {
  title: string;
  note?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="panel">
      <div className="panel-heading">
        <h2 className="panel-title">{title}</h2>
        {note && <span className="muted panel-note">{note}</span>}
      </div>
      {children}
    </div>
  );
}

function Change({
  current,
  previous,
  compact = false,
}: {
  current: number;
  previous: number;
  compact?: boolean;
}) {
  const pct = percentChange(current, previous);
  if (pct === null) {
    return compact ? (
      <span className="change" title="Not used in the period before">
        new
      </span>
    ) : (
      <span className="change">no earlier data</span>
    );
  }
  const sign = pct > 0 ? "+" : "";
  return (
    <span className="change" data-direction={pct > 0 ? "up" : pct < 0 ? "down" : "same"}>
      {sign}
      {pct}%
    </span>
  );
}

function Report({
  current,
  previous,
  range,
  grouping,
  onGrouping,
  filter,
  open,
  bind,
}: {
  current: AnalyticsReport;
  previous: AnalyticsReport;
  range: TimeRange;
  grouping: Grouping;
  onGrouping: (g: Grouping) => void;
  filter: TimelineFilter;
  open: Open;
  bind: Bind;
}) {
  const t = current.totals;
  if (t.activity_count === 0) {
    return (
      <EmptyState title="No recorded activity in this range">
        {previous.totals.activity_count > 0
          ? "There is activity in the period before; choose a longer range to include it."
          : "Analytics only use activity recorded while recording was on."}
      </EmptyState>
    );
  }
  const prevByApp = new Map(previous.apps.map((a) => [a.app_id, a.active_ms]));
  const lastDay = addDays(range.end, -1);
  return (
    <>
      <div className="panel analytics-summary" aria-label="Summary">
        <dl className="summary-list">
          <div>
            <dt>Measured active time</dt>
            <dd>
              {formatDuration(t.active_ms)}{" "}
              <Change current={t.active_ms} previous={previous.totals.active_ms} />
            </dd>
          </div>
          <div>
            <dt>Sessions</dt>
            <dd>
              {t.session_count}{" "}
              <Change current={t.session_count} previous={previous.totals.session_count} />
            </dd>
          </div>
          <div>
            <dt>Applications used</dt>
            <dd>{t.app_count}</dd>
          </div>
          <div>
            <dt>Activities</dt>
            <dd>{t.activity_count}</dd>
          </div>
          <div>
            <dt>Identifiable idle</dt>
            <dd>{formatDuration(t.idle_ms)}</dd>
          </div>
        </dl>
        <p className="muted panel-footnote">
          Changes compare with the {dayEdges(range).length - 1} days before.
          {t.in_progress_ms > 0 &&
            ` Includes ${formatDuration(t.in_progress_ms)} from activity still in progress, counted until now.`}
          {t.overlap_removed_ms > 0 &&
            ` ${formatDuration(t.overlap_removed_ms)} of overlapping records counted once.`}
        </p>
      </div>

      <UsageChart
        current={current}
        previous={previous}
        grouping={grouping}
        onGrouping={onGrouping}
        filter={filter}
        open={open}
        bind={bind}
      />

      <div className="analytics-columns">
        <Panel title="Applications" note="Share of measured time">
          <ul className="hbars">
            {current.apps.slice(0, TOP).map((a) => {
              const pct = share(a.active_ms, t.active_ms);
              const text = `${a.app_name}: ${formatDuration(a.active_ms)} (${String(pct)}%), ${String(a.activity_count)} activities. Open the last day it was used.`;
              return (
                <li key={a.app_id}>
                  <button
                    type="button"
                    className="hbar"
                    {...bind(text)}
                    onClick={() => {
                      open({
                        date: startOfDay(new Date(a.last_seen_at)),
                        mode: "day",
                        filter: { ...filter, appId: a.app_id },
                      });
                    }}
                  >
                    <span className="hbar-label">
                      <span className="app-swatch" style={{ background: colorForApp(a.app_id) }} />
                      {a.app_name}
                    </span>
                    <span className="hbar-track">
                      <span
                        className="hbar-fill"
                        style={{ width: `${String(pct)}%`, background: colorForApp(a.app_id) }}
                      />
                    </span>
                    <span className="hbar-value">{formatDuration(a.active_ms)}</span>
                    <span className="hbar-extra">
                      <Change
                        current={a.active_ms}
                        previous={prevByApp.get(a.app_id) ?? 0}
                        compact
                      />
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
          {current.apps.length > TOP && (
            <p className="muted panel-footnote">
              {current.apps.length - TOP} more applications not shown.
            </p>
          )}
        </Panel>

        <Panel title="Projects" note="Time linked to registered projects">
          <ul className="hbars">
            {current.projects.map((p) => {
              const pct = share(p.active_ms, t.active_ms);
              const name = p.project_name ?? "Not linked to a project";
              const text = `${name}: ${formatDuration(p.active_ms)} (${String(pct)}%)`;
              const inner = (
                <>
                  <span className="hbar-label">{name}</span>
                  <span className="hbar-track">
                    <span
                      className="hbar-fill"
                      data-muted={p.project_id === null || undefined}
                      style={{ width: `${String(pct)}%` }}
                    />
                  </span>
                  <span className="hbar-value">{formatDuration(p.active_ms)}</span>
                  <span className="hbar-extra" />
                </>
              );
              const projectId = p.project_id;
              return (
                <li key={projectId ?? "none"}>
                  {projectId === null ? (
                    <div className="hbar" {...bind(text)} tabIndex={0}>
                      {inner}
                    </div>
                  ) : (
                    <button
                      type="button"
                      className="hbar"
                      {...bind(`${text}. Open on the timeline.`)}
                      onClick={() => {
                        open({ date: lastDay, mode: "month", filter: { ...filter, projectId } });
                      }}
                    >
                      {inner}
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
          {current.projects.every((p) => p.project_id === null) && (
            <p className="muted panel-footnote">
              No time is linked to a registered project in this range. Register projects in
              Projects.
            </p>
          )}
        </Panel>
      </div>

      <Heatmap report={current} filter={filter} open={open} bind={bind} />

      <div className="analytics-columns">
        <SessionChart bins={current.session_bins} filter={filter} open={open} bind={bind} />
        <Panel title="Websites" note="Visits counted · time estimated">
          {current.domains.length === 0 ? (
            <p className="muted">
              No browser pages recorded in this range. Browser activity is recorded only when the
              Chrome integration is turned on in Settings.
            </p>
          ) : (
            <ul className="hbars">
              {current.domains.slice(0, TOP).map((d) => {
                const max = current.domains[0]?.visits ?? 1;
                const text = `${d.domain}: ${String(d.visits)} visits, about ${formatDuration(d.estimated_ms)} (estimated). Last visit ${formatDateTime(d.last_visit_at)}. Open that day.`;
                return (
                  <li key={d.domain}>
                    <button
                      type="button"
                      className="hbar"
                      {...bind(text)}
                      onClick={() => {
                        open({
                          date: startOfDay(new Date(d.last_visit_at)),
                          mode: "day",
                          filter,
                        });
                      }}
                    >
                      <span className="hbar-label">{d.domain}</span>
                      <span className="hbar-track">
                        <span
                          className="hbar-fill"
                          style={{ width: `${String(share(d.visits, max))}%` }}
                        />
                      </span>
                      <span className="hbar-value">{d.visits}</span>
                      <span className="hbar-extra muted">≈ {formatDuration(d.estimated_ms)}</span>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </Panel>
      </div>
    </>
  );
}

function UsageChart({
  current,
  previous,
  grouping,
  onGrouping,
  filter,
  open,
  bind,
}: {
  current: AnalyticsReport;
  previous: AnalyticsReport;
  grouping: Grouping;
  onGrouping: (g: Grouping) => void;
  filter: TimelineFilter;
  open: Open;
  bind: Bind;
}) {
  const groups = groupDays(current.days, grouping);
  const lastGroup = groups[groups.length - 1];
  const before = groupDays(previous.days, grouping);
  const comparable = before.length === groups.length;
  const max = Math.max(
    1,
    ...groups.map((g) => g.activeMs),
    ...(comparable ? before.map((g) => g.activeMs) : []),
  );
  return (
    <Panel
      title="Usage over time"
      note={
        <span className="segmented" role="group" aria-label="Group by">
          {(["day", "week", "month"] as const).map((g) => (
            <button
              key={g}
              type="button"
              className="button"
              aria-pressed={grouping === g}
              onClick={() => {
                onGrouping(g);
              }}
            >
              {g === "day" ? "Daily" : g === "week" ? "Weekly" : "Monthly"}
            </button>
          ))}
        </span>
      }
    >
      <div className="bar-chart" role="group" aria-label="Measured active time per period">
        {groups.map((g, i) => {
          const prev = comparable ? before[i] : undefined;
          const label = groupLabel(g, grouping);
          const text = `${label}: ${formatDuration(g.activeMs)}${
            prev ? ` (previous period: ${formatDuration(prev.activeMs)})` : ""
          }. Open on the timeline.`;
          return (
            <button
              key={g.start.getTime()}
              type="button"
              className="bar"
              {...bind(text)}
              onClick={() => {
                open({ date: g.start, mode: grouping, filter });
              }}
            >
              <span
                className="bar-fill"
                style={{ height: `${String((g.activeMs / max) * 100)}%` }}
              />
              {prev && prev.activeMs > 0 && (
                <span
                  className="bar-prev"
                  style={{ bottom: `${String((prev.activeMs / max) * 100)}%` }}
                  aria-hidden="true"
                />
              )}
            </button>
          );
        })}
      </div>
      <div className="bar-axis" aria-hidden="true">
        <span>{groups[0] ? groupLabel(groups[0], grouping) : ""}</span>
        <span>
          max {formatDuration(max)}
          {comparable && <span className="legend-prev"> · line = previous period</span>}
        </span>
        <span>{lastGroup && groups.length > 1 ? groupLabel(lastGroup, grouping) : ""}</span>
      </div>
    </Panel>
  );
}

function Heatmap({
  report,
  filter,
  open,
  bind,
}: {
  report: AnalyticsReport;
  filter: TimelineFilter;
  open: Open;
  bind: Bind;
}) {
  const grid = heatmap(report.days);
  const max = Math.max(1, ...grid.flat().map((c) => c.activeMs));
  return (
    <Panel title="Activity by day and hour" note="Total measured time in each hour">
      <div className="heatmap" role="grid" aria-label="Activity by weekday and hour">
        <div className="heatmap-row heatmap-hours" role="row" aria-hidden="true">
          <span />
          {Array.from({ length: 24 }, (_, h) => (
            <span key={h}>{h % 3 === 0 ? formatHour(h) : ""}</span>
          ))}
        </div>
        {grid.map((row, w) => (
          <div key={w} className="heatmap-row" role="row">
            <span className="heatmap-day" role="rowheader">
              {WEEKDAYS[w]}
            </span>
            {row.map((cell) => {
              const latest = cell.latestDay;
              const text = `${WEEKDAYS[w] ?? ""} ${formatHour(cell.hour)}: ${formatDuration(cell.activeMs)} over ${String(cell.days)} ${WEEKDAYS[w] ?? ""}${cell.days === 1 ? "" : "s"}${latest ? ". Open the latest one." : ""}`;
              return (
                <button
                  key={cell.hour}
                  type="button"
                  role="gridcell"
                  className="heat-cell"
                  disabled={!latest}
                  style={
                    cell.activeMs > 0 ? { opacity: 0.2 + 0.8 * (cell.activeMs / max) } : undefined
                  }
                  data-empty={cell.activeMs === 0 || undefined}
                  {...bind(text)}
                  onClick={() => {
                    if (latest) open({ date: latest, mode: "day", filter });
                  }}
                />
              );
            })}
          </div>
        ))}
      </div>
    </Panel>
  );
}

function binLabel(b: SessionBin): string {
  const f = (ms: number) =>
    ms >= 3_600_000 ? `${String(ms / 3_600_000)} h` : `${String(ms / 60_000)} min`;
  if (b.max_ms === null) return `${f(b.min_ms)}+`;
  if (b.min_ms === 0) return `< ${f(b.max_ms)}`;
  return `${f(b.min_ms)}–${f(b.max_ms)}`;
}

function SessionChart({
  bins,
  filter,
  open,
  bind,
}: {
  bins: SessionBin[];
  filter: TimelineFilter;
  open: Open;
  bind: Bind;
}) {
  const max = Math.max(1, ...bins.map((b) => b.sessions));
  return (
    <Panel title="Session length" note="Measured active time per session">
      <div className="bar-chart bar-chart-short" role="group" aria-label="Sessions by length">
        {bins.map((b) => {
          const sid = b.latest_session_id;
          const at = b.latest_started_at;
          const text = `${binLabel(b)}: ${String(b.sessions)} session${b.sessions === 1 ? "" : "s"}${
            sid !== null ? ". Open the latest one." : ""
          }`;
          return (
            <button
              key={b.min_ms}
              type="button"
              className="bar"
              disabled={sid === null || at === null}
              {...bind(text)}
              onClick={() => {
                if (sid !== null && at !== null) {
                  open({
                    date: startOfDay(new Date(at)),
                    mode: "day",
                    filter: { ...filter, sessionId: sid },
                  });
                }
              }}
            >
              <span
                className="bar-fill"
                style={{ height: `${String((b.sessions / max) * 100)}%` }}
              />
              <span className="bar-count">{b.sessions > 0 ? b.sessions : ""}</span>
            </button>
          );
        })}
      </div>
      <div className="bar-labels" aria-hidden="true">
        {bins.map((b) => (
          <span key={b.min_ms}>{binLabel(b)}</span>
        ))}
      </div>
    </Panel>
  );
}

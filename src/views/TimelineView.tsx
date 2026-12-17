import { useCallback, useEffect, useState } from "react";
import { useCapture } from "../app/capture";
import type { TimelineTarget } from "../app/navigation";
import { ActivityDetailPanel } from "../components/ActivityDetailPanel";
import { SummaryPanel } from "../components/SummaryPanel";
import { Icon } from "../components/Icon";
import { ViewHeader } from "../components/ViewHeader";
import { TakeScreenshotButton } from "../components/TakeScreenshotButton";
import type { SessionSummary } from "../contracts/records";
import { startOfDay } from "../lib/date";
import { call } from "../lib/ipc";
import {
  containsNow,
  formatRangeLabel,
  fromInputDate,
  rangeFor,
  step,
  toInputDate,
  type ViewMode,
} from "../lib/ranges";
import { utcOffsetMinutes } from "../lib/memoryRange";
import { useAsync } from "../lib/useAsync";
import { DayView } from "./timeline/DayView";
import { FilterBar } from "./timeline/FilterBar";
import { isFiltered, NO_FILTER, type TimelineFilter, toQuery } from "./timeline/filters";
import { MonthView, SessionTable, WeekView } from "./timeline/PeriodView";

const REFRESH_MS = 10_000;
const MODES: { id: ViewMode; label: string }[] = [
  { id: "day", label: "Day" },
  { id: "week", label: "Week" },
  { id: "month", label: "Month" },
];
const PERIOD: Record<ViewMode, string> = { day: "day", week: "week", month: "month" };

function useNow(intervalMs: number): Date {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const id = window.setInterval(() => {
      setNow(new Date());
    }, intervalMs);
    return () => {
      window.clearInterval(id);
    };
  }, [intervalMs]);
  return now;
}

export function TimelineView({ target }: { target?: TimelineTarget | null }) {
  const now = useNow(REFRESH_MS);
  const [mode, setMode] = useState<ViewMode>(target?.mode ?? "day");
  const [anchor, setAnchor] = useState(() => startOfDay(target?.date ?? new Date()));
  const [filter, setFilter] = useState<TimelineFilter>(target?.filter ?? NO_FILTER);
  const [selectedId, setSelectedId] = useState<number | null>(target?.activityId ?? null);
  const [manual, setManual] = useState(0);
  const [showSummary, setShowSummary] = useState(false);
  // Remounts the filter bar when the filter is replaced from outside it.
  const [filterEpoch, setFilterEpoch] = useState(0);
  const { status } = useCapture();
  const recording = status?.state === "running";

  const range = rangeFor(mode, anchor);
  const showsNow = containsNow(range, now);
  const nextStart = step(mode, anchor, 1);
  const canGoForward = nextStart <= now;

  // Re-read every tick while recording into the visible period, and once
  // whenever recording starts, pauses, resumes or stops.
  const live = showsNow && recording ? now.getTime() : 0;
  const refresh = `${String(manual)}:${status?.state ?? ""}:${String(live)}`;

  const [sessions] = useAsync(
    () => call("get_sessions", { start: range.start.getTime(), end: range.end.getTime() }),
    [mode, range.start.getTime(), refresh],
  );
  const sessionList: SessionSummary[] = sessions.status === "ok" ? sessions.data : [];

  const updateFilter = useCallback((f: TimelineFilter) => {
    setFilter(f);
  }, []);
  const openDay = (day: Date) => {
    setMode("day");
    setAnchor(startOfDay(day));
  };
  const label = formatRangeLabel(mode, range);

  return (
    <section className="view" aria-labelledby="timeline-title">
      <ViewHeader
        title="Timeline"
        actions={
          <>
            <button
              type="button"
              className="button"
              aria-pressed={showSummary}
              onClick={() => {
                setShowSummary((s) => !s);
              }}
            >
              Summary
            </button>
            <TakeScreenshotButton
              onTaken={() => {
                setManual((r) => r + 1);
              }}
            />
            <div className="segmented" role="group" aria-label="Timeline scale">
              {MODES.map((m) => (
                <button
                  key={m.id}
                  type="button"
                  className="button"
                  aria-pressed={mode === m.id}
                  onClick={() => {
                    setMode(m.id);
                  }}
                >
                  {m.label}
                </button>
              ))}
            </div>
            <div className="day-nav" role="group" aria-label="Date navigation">
              <button
                type="button"
                className="button button-icon"
                aria-label={`Previous ${PERIOD[mode]}`}
                onClick={() => {
                  setAnchor((a) => step(mode, a, -1));
                }}
              >
                <Icon name="chevronLeft" />
              </button>
              <button
                type="button"
                className="button"
                disabled={showsNow}
                onClick={() => {
                  setAnchor(startOfDay(new Date()));
                }}
              >
                Today
              </button>
              <button
                type="button"
                className="button button-icon"
                aria-label={`Next ${PERIOD[mode]}`}
                disabled={!canGoForward}
                onClick={() => {
                  setAnchor((a) => step(mode, a, 1));
                }}
              >
                <Icon name="chevronRight" />
              </button>
              <input
                className="input input-date"
                type="date"
                aria-label="Go to date"
                max={toInputDate(now)}
                value={toInputDate(anchor)}
                onChange={(e) => {
                  const d = fromInputDate(e.target.value);
                  if (d && d <= now) setAnchor(d);
                }}
              />
            </div>
          </>
        }
      />
      <p className="timeline-date" id="timeline-title">
        {label}
      </p>
      <FilterBar
        key={filterEpoch}
        value={filter}
        onChange={updateFilter}
        sessions={sessionList}
        showDayInSession={mode !== "day"}
      />
      {sessions.status === "error" && (
        <p className="inline-notice" role="alert">
          {sessions.error.message}
        </p>
      )}

      {showSummary && (
        <SummaryPanel
          request={{
            filter: toQuery(filter, range.start.getTime(), range.end.getTime()),
            label: isFiltered(filter) ? `${label} (filtered)` : label,
            utc_offset_minutes: utcOffsetMinutes(now),
          }}
          onOpenReference={(r) => {
            setMode("day");
            setAnchor(startOfDay(new Date(r.open_at)));
            setFilter(NO_FILTER);
            setFilterEpoch((n) => n + 1);
            setSelectedId(r.activity_id);
          }}
        />
      )}

      <div className="timeline-layout" data-detail={selectedId !== null || undefined}>
        <div className="timeline-main">
          {mode === "day" && (
            <DayView
              range={range}
              filter={filter}
              sessions={sessionList}
              now={now.getTime()}
              refresh={refresh}
              recording={recording}
              selectedId={selectedId}
              onSelect={setSelectedId}
            />
          )}
          {mode === "week" && (
            <WeekView
              range={range}
              filter={filter}
              refresh={refresh}
              now={now}
              onOpenDay={openDay}
            />
          )}
          {mode === "month" && (
            <MonthView
              range={range}
              filter={filter}
              refresh={refresh}
              now={now}
              onOpenDay={openDay}
            />
          )}
          {mode !== "day" && (
            <SessionTable
              sessions={sessionList}
              now={now.getTime()}
              onOpen={(s) => {
                openDay(new Date(s.started_at));
                setFilter({ ...filter, sessionId: s.id });
              }}
            />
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

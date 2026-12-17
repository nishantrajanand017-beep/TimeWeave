import { addDays, startOfDay } from "./date";
import { startOfMonth, startOfWeek, type TimeRange } from "./ranges";

/** Ranges offered for questions (the backend searches at most 92 days). */
export const MEMORY_RANGES = [
  { id: "today", label: "Today" },
  { id: "yesterday", label: "Yesterday" },
  { id: "7d", label: "Last 7 days" },
  { id: "30d", label: "Last 30 days" },
  { id: "90d", label: "Last 90 days" },
] as const;

export type MemoryRangeId = (typeof MEMORY_RANGES)[number]["id"];

export interface LabelledRange extends TimeRange {
  label: string;
}

export function memoryRange(id: MemoryRangeId, now: Date): LabelledRange {
  const today = startOfDay(now);
  const tomorrow = addDays(today, 1);
  const label = MEMORY_RANGES.find((r) => r.id === id)?.label ?? id;
  switch (id) {
    case "today":
      return { start: today, end: tomorrow, label };
    case "yesterday":
      return { start: addDays(today, -1), end: today, label };
    case "7d":
      return { start: addDays(today, -6), end: tomorrow, label };
    case "30d":
      return { start: addDays(today, -29), end: tomorrow, label };
    case "90d":
      return { start: addDays(today, -89), end: tomorrow, label };
  }
}

const WEEKDAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

/**
 * A time range named in a question ("yesterday", "last week", "on
 * Tuesday"), or `null`. Only unambiguous phrases are recognized; the
 * chosen range is shown to the user, who can change it.
 */
export function rangeFromQuestion(question: string, now: Date): LabelledRange | null {
  const q = question.toLowerCase();
  const today = startOfDay(now);
  const tomorrow = addDays(today, 1);
  const has = (re: RegExp) => re.test(q);
  if (has(/\btoday\b|\bthis (morning|afternoon|evening)\b/)) {
    return { start: today, end: tomorrow, label: "Today" };
  }
  if (has(/\byesterday\b/)) {
    return { start: addDays(today, -1), end: today, label: "Yesterday" };
  }
  if (has(/\bthis week\b/)) {
    return { start: startOfWeek(today), end: tomorrow, label: "This week" };
  }
  if (has(/\blast week\b/)) {
    const thisWeek = startOfWeek(today);
    return { start: addDays(thisWeek, -7), end: thisWeek, label: "Last week" };
  }
  if (has(/\bthis month\b/)) {
    return { start: startOfMonth(today), end: tomorrow, label: "This month" };
  }
  if (has(/\blast month\b/)) {
    const thisMonth = startOfMonth(today);
    const prev = startOfMonth(addDays(thisMonth, -1));
    return { start: prev, end: thisMonth, label: "Last month" };
  }
  const day = WEEKDAYS.findIndex((d) => new RegExp(`\\b(on|last) ${d}\\b`).test(q));
  if (day >= 0) {
    // The most recent such day before today.
    let back = (today.getDay() - day + 7) % 7;
    if (back === 0) back = 7;
    const start = addDays(today, -back);
    const name = (WEEKDAYS[day] ?? "").replace(/^./, (c) => c.toUpperCase());
    return { start, end: addDays(start, 1), label: name };
  }
  return null;
}

/** Minutes east of UTC now (the backend formats times with it). */
export function utcOffsetMinutes(now: Date): number {
  return -now.getTimezoneOffset();
}

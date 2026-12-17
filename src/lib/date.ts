/** Local-time date helpers for the timeline. Storage is always UTC ms. */

export const MS_PER_HOUR = 3_600_000;
export const MS_PER_DAY = 24 * MS_PER_HOUR;

export function startOfDay(date: Date): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate());
}

export function addDays(date: Date, days: number): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + days);
}

export function isSameDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

/** Fraction (0–1) of the local day elapsed at `at`, relative to `day`. */
export function dayFraction(day: Date, at: Date): number {
  const start = startOfDay(day).getTime();
  const end = addDays(day, 1).getTime();
  return Math.min(1, Math.max(0, (at.getTime() - start) / (end - start)));
}

export function formatDayLabel(date: Date, locale?: string): string {
  return date.toLocaleDateString(locale, {
    weekday: "long",
    year: "numeric",
    month: "long",
    day: "numeric",
  });
}

export function formatHour(hour: number): string {
  return `${String(hour).padStart(2, "0")}:00`;
}

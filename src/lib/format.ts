/** Display formatting for stored records (local time; storage is UTC ms). */

export function formatTime(ms: number, locale?: string): string {
  return new Date(ms).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
}

export function formatDateTime(ms: number, locale?: string): string {
  return new Date(ms).toLocaleString(locale, {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/** Compact duration: `45s`, `12m`, `1h 05m`. */
export function formatDuration(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  if (total < 60) return `${String(total)}s`;
  const minutes = Math.floor(total / 60);
  if (minutes < 60) return `${String(minutes)}m`;
  const hours = Math.floor(minutes / 60);
  return `${String(hours)}h ${String(minutes % 60).padStart(2, "0")}m`;
}

const END_REASON: Record<string, string> = {
  switched: "Switched",
  idle: "Idle",
  excluded: "Excluded window",
  paused: "Paused",
  stopped: "Stopped",
  interrupted: "Interrupted",
};

export function formatEndReason(reason: string | null): string {
  if (reason === null) return "In progress";
  return END_REASON[reason] ?? reason;
}

/** Title to show for an activity (titles may legitimately be empty). */
export function displayTitle(title: string): string {
  return title.trim() === "" ? "(no window title)" : title;
}

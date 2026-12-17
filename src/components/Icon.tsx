/** Minimal 16px line icons. Stroke uses `currentColor`. */

const PATHS = {
  clock: "M8 1.75a6.25 6.25 0 1 0 0 12.5 6.25 6.25 0 0 0 0-12.5ZM8 4.5V8l2.5 1.75",
  timeline: "M2 4h12M2 8h12M2 12h12M5 2.5v3M10 6.5v3M7 10.5v3",
  search: "M7 2.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9ZM10.5 10.5 13.5 13.5",
  folder:
    "M2 4.5c0-.55.45-1 1-1h3l1.5 1.5H13c.55 0 1 .45 1 1V12c0 .55-.45 1-1 1H3c-.55 0-1-.45-1-1V4.5Z",
  shield: "M8 1.75 13 3.5V7.5c0 3-2.2 5.3-5 6.75C5.2 12.8 3 10.5 3 7.5V3.5L8 1.75Z",
  settings:
    "M8 5.75a2.25 2.25 0 1 0 0 4.5 2.25 2.25 0 0 0 0-4.5ZM8 1.5v1.75M8 12.75v1.75M1.5 8h1.75M12.75 8h1.75M3.4 3.4l1.25 1.25M11.35 11.35l1.25 1.25M3.4 12.6l1.25-1.25M11.35 4.65l1.25-1.25",
  chevronLeft: "M10 3.5 5.5 8 10 12.5",
  chevronRight: "M6 3.5 10.5 8 6 12.5",
  camera:
    "M2 5.5c0-.55.45-1 1-1h2l1-1.5h4l1 1.5h2c.55 0 1 .45 1 1V12c0 .55-.45 1-1 1H3c-.55 0-1-.45-1-1V5.5ZM8 6.25a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5Z",
  close: "M4 4l8 8M12 4l-8 8",
  chart: "M2.5 13.5h11M4.5 11V8M7.5 11V4.5M10.5 11V6.5M13 11V9",
  memory:
    "M2.5 4c0-.55.45-1 1-1h9c.55 0 1 .45 1 1v6c0 .55-.45 1-1 1H7l-3 2.5V11h-.5c-.55 0-1-.45-1-1V4ZM5.5 6h5M5.5 8h3",
  graph:
    "M4 4.5a1.75 1.75 0 1 0 0 3.5 1.75 1.75 0 0 0 0-3.5ZM12 2.5a1.75 1.75 0 1 0 0 3.5 1.75 1.75 0 0 0 0-3.5ZM11.5 10.5a1.75 1.75 0 1 0 0 3.5 1.75 1.75 0 0 0 0-3.5ZM5.6 5.6l4.7-1.1M5.5 7.1l4.4 4.1",
} as const;

export type IconName = keyof typeof PATHS;

export function Icon({ name, label }: { name: IconName; label?: string }) {
  return (
    <svg
      className="icon"
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.25"
      strokeLinecap="round"
      strokeLinejoin="round"
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    >
      <path d={PATHS[name]} />
    </svg>
  );
}

/**
 * A stable, muted color per application so blocks of different apps are
 * easy to tell apart. Low saturation keeps the charcoal theme calm.
 */

export const APP_COLORS = [
  "#5b8def", // accent blue
  "#62a88f", // sage
  "#b58a5a", // ochre
  "#8e7cc3", // lavender
  "#5aa3b5", // teal
  "#b36b7d", // rose
  "#8a9a5b", // olive
  "#7f8fa6", // slate
] as const;

export function colorForApp(appId: string): string {
  let h = 2166136261;
  for (let i = 0; i < appId.length; i++) {
    h ^= appId.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return APP_COLORS[Math.abs(h) % APP_COLORS.length] ?? APP_COLORS[0];
}

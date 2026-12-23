// The numbers in Settings, as the server takes them (src/settings.rs).

/** Minutes between asking GitHub, minutes to wait for a deploy, builds listed: the least and the most. */
export const RANGES = {
  check_minutes: [5, 1440],
  deploy_wait_minutes: [16, 240],
  builds_listed: [1, 100],
} as const;

/** Reads a typed number: a whole one from `min` to `max`, or null if it can't be one. */
export function wholeOf(text: string, min: number, max: number): number | null {
  const t = text.trim();
  if (!/^\d+$/.test(t)) return null;
  const n = +t;
  return n >= min && n <= max ? n : null;
}

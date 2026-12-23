// Days, times and lengths as otto's pages write them.

const time = (at: number) => new Date(at).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });

/** Midnight at the start of a moment's day, `ago` days before it. */
function dayStart(at: number, ago = 0): number {
  const d = new Date(at);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() - ago).getTime();
}

/** "Today", "Yesterday", or "Mon, Dec 21", with the year when it isn't this one. */
export function dayName(at: number, now: number): string {
  const day = dayStart(at);
  if (day === dayStart(now)) return 'Today';
  if (day === dayStart(now, 1)) return 'Yesterday';
  const year = new Date(at).getFullYear() === new Date(now).getFullYear() ? undefined : 'numeric';
  return new Date(at).toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric', year });
}

/** "6:26 PM" today, "Yesterday, 6:26 PM" before that. */
export function momentText(at: number, now: number): string {
  const day = dayName(at, now);
  return day === 'Today' ? time(at) : `${day}, ${time(at)}`;
}

export { time as timeOfDay };

/** How long something took: "11 s", "1 min 4 s". */
export function tookText(from: number, to: number): string {
  const s = Math.max(1, Math.round((to - from) / 1000));
  const [min, rest] = [Math.floor(s / 60), s % 60];
  return min ? `${min} min${rest ? ` ${rest} s` : ''}` : `${s} s`;
}

/** Things in a list, newest first, under the day each happened. */
export function byDay<T>(list: T[], at: (one: T) => number, now: number): { day: string; list: T[] }[] {
  const days: { day: string; list: T[] }[] = [];
  for (const one of list) {
    const day = dayName(at(one), now);
    const last = days.at(-1);
    if (last?.day === day) last.list.push(one);
    else days.push({ day, list: [one] });
  }
  return days;
}

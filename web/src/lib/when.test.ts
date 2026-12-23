import { expect, it } from 'vitest';
import { byDay, dayName, momentText, tookText } from './when';

const now = new Date(2026, 11, 23, 9, 30).getTime();
const at = (day: number, hour: number, year = 2026) => new Date(year, 11, day, hour, 5).getTime();

it('names a day', () => {
  expect(dayName(at(23, 0), now)).toBe('Today');
  expect(dayName(at(22, 23), now)).toBe('Yesterday');
  expect(dayName(at(20, 12), now)).toContain('20');
  expect(dayName(at(20, 12), now)).not.toContain('2026');
  expect(dayName(at(20, 12, 2025), now)).toContain('2025');
  expect(momentText(at(22, 12), now)).toMatch(/^Yesterday, /);
  expect(momentText(at(23, 8), now)).not.toContain('Today');
});

it('says how long something took', () => {
  expect(tookText(0, 200)).toBe('1 s');
  expect(tookText(0, 11_400)).toBe('11 s');
  expect(tookText(0, 64_000)).toBe('1 min 4 s');
  expect(tookText(0, 120_000)).toBe('2 min');
});

it('groups a list by day, in its own order', () => {
  const days = byDay([at(23, 8), at(23, 7), at(22, 9), at(1, 9)], (t) => t, now);
  expect(days.map((d) => d.list.length)).toEqual([2, 1, 1]);
  expect(days[0]!.day).toBe('Today');
});

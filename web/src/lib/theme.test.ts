import { expect, it } from 'vitest';
import { isAccent, keepTheme, lastTheme } from './theme';

it('starts in the color this browser kept, or blue', () => {
  const kept = new Map<string, string>();
  const storage = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) };
  expect(lastTheme(storage)).toBe('blue');
  keepTheme('green', storage);
  expect(lastTheme(storage)).toBe('green');
  kept.set('otto.themeColor', 'beige');
  expect(lastTheme(storage)).toBe('blue');
  expect(isAccent('violet')).toBe(true);
  expect(isAccent('beige')).toBe(false);
});

import { expect, it } from 'vitest';
import { wholeOf } from './settings';

it('reads only a whole number the server takes', () => {
  expect(wholeOf(' 30 ', 5, 1440)).toBe(30);
  for (const bad of ['', '4', '1441', '5.5', '-10', 'ten', '1e2']) expect(wholeOf(bad, 5, 1440), bad).toBeNull();
});

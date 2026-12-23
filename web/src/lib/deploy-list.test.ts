import { expect, it } from 'vitest';
import { merged } from './deploy-list.svelte';
import type { Deploy } from './types';

const ids = (...list: number[]) => list.map((id) => ({ id }) as Deploy);

it('puts the newest deploys over the ones already here', () => {
  expect(merged(ids(5, 4, 3), ids(4, 3, 2, 1)).map((d) => d.id)).toEqual([5, 4, 3, 2, 1]);
  expect(merged(ids(2, 1), []).map((d) => d.id)).toEqual([2, 1]);
  expect(merged([], ids(1)).map((d) => d.id)).toEqual([1]);
});

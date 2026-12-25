import { expect, it } from 'vitest';
import { newBuildTokenUrl, newTokenUrl } from './token';

it('asks GitHub for a read-only token named for the app', () => {
  const url = new URL(newTokenUrl({ shown_name: 'nikhilpaleti.com', repo: 'Nikhil-Paleti/site' }));
  expect(url.origin + url.pathname).toBe('https://github.com/settings/personal-access-tokens/new');
  expect(url.searchParams.get('contents')).toBe('read');
  expect(url.searchParams.get('target_name')).toBe('Nikhil-Paleti');
  expect(url.searchParams.get('name')).toBe('otto nikhilpaleti.com');
});

it('asks GitHub for a token that can only start builds', () => {
  const q = new URL(newBuildTokenUrl('Nikhil-Paleti/slate')).searchParams;
  expect(q.get('actions')).toBe('write');
  expect(q.get('contents')).toBeNull();
  expect(q.get('target_name')).toBe('Nikhil-Paleti');
  expect(new URL(newBuildTokenUrl()).searchParams.has('target_name')).toBe(false);
});

import { expect, it } from 'vitest';
import { pathTo, routeOf, type Route } from './route';

const at = (path: string) => routeOf(new URL(path, 'https://otto.test'));

it('gives every page an address that opens it again', () => {
  const pages: Route[] = [
    { page: 'overview' },
    { page: 'app', app: 'slate' },
    { page: 'deploys', app: undefined },
    { page: 'deploys', app: 'kite' },
    { page: 'deploy', id: 41 },
    { page: 'settings', section: 'github' },
  ];
  for (const page of pages) expect(at(pathTo(page))).toEqual(page);
});

it('opens Overview for an address that is none of them', () => {
  for (const path of ['/', '/apps', '/apps/', '/nope', '/deploys/x', '/deploys/0', '/apps/slate/more'])
    expect(at(path), path).toEqual({ page: 'overview' });
  expect(at('/settings')).toEqual({ page: 'settings', section: 'apps' });
  expect(at('/settings/nope')).toEqual({ page: 'settings', section: 'apps' });
});

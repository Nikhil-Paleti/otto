import { describe, expect, it } from 'vitest';
import { canDeployLatest, isBefore, rollbackTarget, shortTag, standing, whatHappens, whatWentWrong } from './status';
import type { AppView, Deploy, DeployKind, DeployStatus, Release } from './types';

const rel = (tag: string): Release => ({ tag, title: tag, published_at: null, url: '', site: false });

function app(current: string | null, tags: string[]): AppView {
  const releases = tags.map(rel);
  return {
    name: 'slate',
    repo: 'Nikhil-Paleti/slate',
    current,
    latest: releases[0] ?? null,
    releases,
    checked_at: null,
    check_error: null,
    last_deploy: null,
    private: false,
    token_saved: false,
    can_build: false,
    built_at: null,
  };
}

const deploy = (status: DeployStatus, release: string, kind: DeployKind = 'deploy'): Deploy => ({
  id: 1,
  app: 'slate',
  release,
  previous: 'main-aaaaaaa',
  kind,
  by_user: 'Nikhil',
  started_at: Date.parse('2026-12-22T06:00:00Z'),
  finished_at: Date.parse('2026-12-22T06:00:11Z'),
  status,
  exit_code: 0,
});

describe('status', () => {
  it('shortens long hashes', () => {
    expect(shortTag('main-d89888c0d89888c0d8')).toBe('main-d89888c');
    expect(shortTag('main-90aac0b')).toBe('main-90aac0b');
  });

  it('says where an app stands', () => {
    expect(standing(app(null, [])).label).toBe('No releases yet');
    expect(standing(app(null, ['main-bbbbbbb'])).label).toBe('Running version not known yet');
    expect(standing(app('main-bbbbbbb', ['main-bbbbbbb'])).label).toBe('Up to date');
    expect(standing(app('main-aaaaaaa', ['main-bbbbbbb', 'main-aaaaaaa'])).label).toBe(
      'Update ready',
    );
  });

  it('rolls back to the release before the one that runs', () => {
    const a = app('main-bbbbbbb', ['main-ccccccc', 'main-bbbbbbb', 'main-aaaaaaa']);
    expect(rollbackTarget(a)?.tag).toBe('main-aaaaaaa');
    expect(rollbackTarget(app('main-aaaaaaa', ['main-bbbbbbb', 'main-aaaaaaa']))).toBeNull();
    expect(rollbackTarget(app(null, ['main-bbbbbbb', 'main-aaaaaaa']))).toBeNull();
    expect(rollbackTarget(app('main-zzzzzzz', ['main-bbbbbbb']))).toBeNull();
  });

  it('knows a build from releases before and after it', () => {
    const a = app('main-ccccccc', ['main-bbbbbbb', 'main-aaaaaaa']);
    a.built_at = '2026-12-22T06:00:00Z';
    for (const r of a.releases) r.published_at = '2026-12-22T05:00:00Z';
    expect(standing(a).label).toBe('Built on the server');
    expect(canDeployLatest(a)).toBe(false);
    expect(rollbackTarget(a)?.tag).toBe('main-bbbbbbb');

    a.releases[0]!.published_at = '2026-12-22T07:00:00Z';
    expect(standing(a).label).toBe('Update ready');
    expect(canDeployLatest(a)).toBe(true);
    expect(rollbackTarget(a)?.tag).toBe('main-aaaaaaa');

    const only = { ...app('main-ccccccc', []), built_at: '2026-12-22T06:00:00Z' };
    expect(standing(only).label).toBe('Built on the server');
    expect(rollbackTarget(only)).toBeNull();
  });

  it('says what a deploy does to an app and to a site', () => {
    const a = app(null, []);
    const r = rel('main-bbbbbbb');
    expect(whatHappens(a, r)).toContain('stops for a few seconds');
    expect(whatHappens(a, { ...r, site: true })).toContain('Nothing stops');
  });

  it('offers Deploy latest only when it would change something', () => {
    expect(canDeployLatest(app('main-bbbbbbb', ['main-bbbbbbb']))).toBe(false);
    expect(canDeployLatest(app(null, ['main-bbbbbbb']))).toBe(true);
    expect(canDeployLatest(app(null, []))).toBe(false);
  });

  it('tells a rollback from a deploy', () => {
    const a = app('main-bbbbbbb', ['main-ddddddd', 'main-ccccccc', 'main-bbbbbbb', 'main-aaaaaaa']);
    expect(a.releases.map((r) => isBefore(a, r))).toEqual([false, false, false, true]);
    expect(isBefore({ ...a, current: null }, a.releases[3]!)).toBe(false);
    expect(isBefore({ ...a, current: 'main-zzzzzzz' }, a.releases[3]!)).toBe(false);
  });

  it('says what a deploy that went wrong means', () => {
    expect(whatWentWrong(deploy('ok', 'main-bbbbbbb'))).toBeNull();
    expect(whatWentWrong(deploy('rolled_back', 'main-bbbbbbb'))?.title).toBe('slate is running main-aaaaaaa again');
    expect(whatWentWrong(deploy('refused', 'main-bbbbbbb'))?.title).toBe('Nothing changed');
  });
});

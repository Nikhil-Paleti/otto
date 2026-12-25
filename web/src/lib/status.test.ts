import { describe, expect, it } from 'vitest';
import { canDeployLatest, isBefore, needsBuild, newerBuilds, shortTag, standing, whatBuildingDoes, whatHappens, whatsLeft, whatWentWrong } from './status';
import type { AppView, Deploy, DeployKind, DeployStatus, Main, Release } from './types';

const rel = (tag: string): Release => ({ tag, title: tag, published_at: null, url: '', site: false });

function app(current: string | null, tags: string[]): AppView {
  const releases = tags.map(rel);
  return {
    name: 'slate',
    shown_name: 'slate',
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
    github_build: null,
    main: null,
    added: null,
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
  build_url: null,
});

describe('status', () => {
  it('shortens long hashes', () => {
    expect(shortTag('main-d89888c0d89888c0d8')).toBe('main-d89888c');
    expect(shortTag('main-90aac0b')).toBe('main-90aac0b');
  });

  it('says where an app stands, and which group that puts it in', () => {
    const where = (a: AppView) => [standing(a).label, standing(a).group];
    expect(where(app(null, []))).toEqual(['No releases yet', 'look']);
    expect(where({ ...app(null, []), can_build: true })).toEqual(['Not built yet', 'ready']);
    expect(where(app(null, ['main-bbbbbbb']))).toEqual(['Not known yet', 'ready']);
    expect(where(app('main-bbbbbbb', ['main-bbbbbbb']))).toEqual(['Up to date', 'ok']);
    const old = app('main-aaaaaaa', ['main-bbbbbbb', 'main-aaaaaaa']);
    expect(where(old)).toEqual(['Update ready', 'ready']);
    expect(where({ ...old, last_deploy: deploy('running', 'main-bbbbbbb') })).toEqual(['Deploying', 'now']);
    expect(where({ ...old, last_deploy: deploy('building', 'main-ccccccc') })).toEqual(['Building', 'now']);
    expect(where({ ...old, check_error: 'no' })).toEqual(["Can't check GitHub", 'look']);
    expect(where({ ...old, private: true, check_error: 'no' })).toEqual(['Needs a token', 'look']);
    expect(where({ ...old, private: true, token_saved: true })).toEqual(['Update ready', 'ready']);
  });

  it('asks for a look after a deploy went wrong, until a newer build is out', () => {
    const a = app('main-aaaaaaa', ['main-bbbbbbb', 'main-aaaaaaa']);
    a.last_deploy = deploy('rolled_back', 'main-bbbbbbb');
    expect(standing(a)).toEqual({ label: 'Rolled back', color: 'warn', group: 'look' });

    const newer = rel('main-ccccccc');
    newer.published_at = '2026-12-22T07:00:00Z';
    a.releases = [newer, ...a.releases];
    a.latest = newer;
    expect(standing(a).label).toBe('Update ready');
    // But not while it may be down.
    a.last_deploy = deploy('broken', 'main-bbbbbbb');
    expect(standing(a)).toMatchObject({ color: 'danger', group: 'look' });

    // A rollback that didn't take leaves it as it was.
    const same = app('main-bbbbbbb', ['main-bbbbbbb', 'main-aaaaaaa']);
    same.last_deploy = deploy('rolled_back', 'main-aaaaaaa', 'rollback');
    expect(standing(same).label).toBe('Up to date');
    // A build that failed has no release to be newer than.
    const site = { ...app(null, []), can_build: true, last_deploy: deploy('build_failed', 'main-ddddddd', 'build') };
    expect(standing(site)).toMatchObject({ label: 'Build failed', group: 'look' });
  });

  it('tells a rollback from a deploy, and counts the newer builds', () => {
    const a = app('main-bbbbbbb', ['main-ddddddd', 'main-ccccccc', 'main-bbbbbbb', 'main-aaaaaaa']);
    expect(a.releases.map((r) => isBefore(a, r))).toEqual([false, false, false, true]);
    expect(newerBuilds(a)).toBe(2);
    expect(newerBuilds({ ...a, current: 'main-ddddddd' })).toBe(0);
    expect(isBefore({ ...a, current: null }, a.releases[3]!)).toBe(false);
    expect(isBefore({ ...a, current: 'main-zzzzzzz' }, a.releases[3]!)).toBe(false);
  });

  it('knows a build from releases before and after it', () => {
    const a = app('main-ccccccc', ['main-bbbbbbb', 'main-aaaaaaa']);
    a.built_at = '2026-12-22T06:00:00Z';
    for (const r of a.releases) r.published_at = '2026-12-22T05:00:00Z';
    expect(standing(a).label).toBe('Built on the server');
    expect(canDeployLatest(a)).toBe(false);
    expect(a.releases.map((r) => isBefore(a, r))).toEqual([true, true]);

    a.releases[0]!.published_at = '2026-12-22T07:00:00Z';
    expect(standing(a).label).toBe('Update ready');
    expect(canDeployLatest(a)).toBe(true);
    expect(a.releases.map((r) => isBefore(a, r))).toEqual([false, true]);
    expect(newerBuilds(a)).toBe(1);
  });

  it('compares a site the server builds with main', () => {
    const site = (running: Main['running'], current = 'main-aaaaaaa', tags: string[] = []): AppView => ({
      ...app(current, tags),
      can_build: true,
      main: { tag: 'main-ccccccc', title: 'A new photo', committed_at: '2026-12-22T07:00:00Z', running },
    });
    const where = (a: AppView) => [standing(a).label, standing(a).group, needsBuild(a)];
    expect(where(site('newest', 'main-ccccccc'))).toEqual(['Up to date', 'ok', false]);
    expect(where(site('older'))).toEqual(['New commits', 'ready', true]);
    expect(where(site('unknown'))).toEqual(['Differs from main', 'ready', true]);
    expect(where({ ...site(null), current: null })).toEqual(['Not built yet', 'ready', true]);
    // A release from before doesn't count, and one of that very commit goes in without a build.
    expect(where(site('older', 'main-aaaaaaa', ['main-bbbbbbb', 'main-aaaaaaa']))).toEqual(['New commits', 'ready', true]);
    expect(where(site('older', 'main-aaaaaaa', ['main-ccccccc', 'main-aaaaaaa']))).toEqual(['Update ready', 'ready', false]);
    expect(canDeployLatest(site('older', 'main-aaaaaaa', ['main-bbbbbbb', 'main-aaaaaaa']))).toBe(false);
    expect(canDeployLatest(site('older', 'main-aaaaaaa', ['main-ccccccc', 'main-aaaaaaa']))).toBe(true);

    // A build that failed counts until main moves on.
    const failed = { ...site('older'), last_deploy: deploy('build_failed', 'main-ccccccc', 'build') };
    expect(where(failed)).toEqual(['Build failed', 'look', false]);
    expect(where({ ...failed, last_deploy: deploy('build_failed', 'main-bbbbbbb', 'build') })).toEqual(['New commits', 'ready', true]);
  });

  it('says a site is switched over, not stopped', () => {
    const a = app('main-aaaaaaa', ['main-bbbbbbb', 'main-aaaaaaa']);
    expect(whatHappens(a, a.latest!)).toContain('slate stops');
    expect(whatHappens(a, { ...a.latest!, site: true })).toContain('Nothing stops');
  });

  it('says what a new site or app still needs, and what its first deploy does', () => {
    const site: AppView = { ...app(null, ['main-bbbbbbb']), shown_name: 'blog.example.com', added: 'site', can_build: true };
    expect(whatsLeft(site)).toContain('Point blog.example.com at this server');
    expect(whatsLeft({ ...site, added: 'app' })).toContain('first install');
    expect(whatBuildingDoes(site)).toContain('Caddy');
    expect(whatHappens(site, { ...rel('main-bbbbbbb'), site: true })).toContain('Caddy');
    expect(whatBuildingDoes({ ...site, current: 'main-aaaaaaa' })).not.toContain('Caddy');
    expect(whatBuildingDoes({ ...site, added: null })).not.toContain('Caddy');
  });

  it('says what a deploy that went wrong means', () => {
    expect(whatWentWrong(deploy('ok', 'main-bbbbbbb'), 'slate')).toBeNull();
    expect(whatWentWrong(deploy('rolled_back', 'main-bbbbbbb'), 'My slate')?.title).toBe('My slate is running main-aaaaaaa again');
    expect(whatWentWrong(deploy('refused', 'main-bbbbbbb'), 'slate')?.title).toBe('Nothing changed');
  });
});

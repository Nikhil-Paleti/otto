import { describe, expect, it } from 'vitest';
import { canDeployLatest, rollbackTarget, shortTag, standing, whatHappens } from './status';
import type { AppView, Release } from './types';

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
  };
}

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
});

// Words and colours for what otto shows about an app and its deploys.
import type { DotState } from 'mica';
import type { AppView, DeployStatus, Release } from './types';

export const STATUS: Record<DeployStatus, { label: string; dot: DotState; badge: string }> = {
  running: { label: 'Running', dot: 'busy', badge: 'info' },
  ok: { label: 'Deployed', dot: 'ok', badge: 'ok' },
  rolled_back: { label: 'Rolled back by itself', dot: 'warn', badge: 'warn' },
  broken: { label: "Failed, couldn't roll back", dot: 'error', badge: 'danger' },
  refused: { label: 'Refused, nothing changed', dot: 'off', badge: 'gray' },
  failed: { label: 'Failed', dot: 'error', badge: 'danger' },
  interrupted: { label: 'otto restarted mid-deploy', dot: 'warn', badge: 'warn' },
};

/** The short commit hash in a `main-<hash>` tag. */
export function shortTag(tag: string): string {
  return tag.startsWith('main-') ? `main-${tag.slice(5, 12)}` : tag;
}

/** Where an app stands, for its badge. */
export function standing(app: AppView): { label: string; color: string } {
  if (app.last_deploy?.status === 'running') return { label: 'Deploying', color: 'info' };
  if (!app.latest) return { label: 'No releases yet', color: 'gray' };
  if (!app.current) return { label: 'Running version not known yet', color: 'gray' };
  if (app.current === app.latest.tag) return { label: 'Up to date', color: 'ok' };
  return { label: 'Update ready', color: 'info' };
}

/**
 * The release to roll back to: the newest one older than what runs now.
 * None when otto doesn't know what runs, or it's the oldest listed.
 */
export function rollbackTarget(app: AppView): Release | null {
  if (!app.current) return null;
  const at = app.releases.findIndex((r) => r.tag === app.current);
  if (at < 0) return null;
  return app.releases[at + 1] ?? null;
}

/** Whether Deploy latest has anything to do. */
export function canDeployLatest(app: AppView): boolean {
  return !!app.latest && app.current !== app.latest.tag;
}

// Words and colours for what otto shows about an app and its deploys.
import type { DotState } from 'mica';
import type { AppView, Deploy, DeployKind, DeployStatus, Release } from './types';

/** `short` is for a history row, where the app's name needs the room on a phone. */
export const STATUS: Record<
  DeployStatus,
  { label: string; short: string; dot: DotState; badge: 'info' | 'ok' | 'warn' | 'danger' | 'gray' }
> = {
  running: { label: 'Deploying', short: 'Deploying', dot: 'busy', badge: 'info' },
  ok: { label: 'Deployed', short: 'Deployed', dot: 'ok', badge: 'ok' },
  rolled_back: { label: 'Rolled back by itself', short: 'Rolled back', dot: 'warn', badge: 'warn' },
  broken: {
    label: "Failed, couldn't roll back",
    short: "Couldn't roll back",
    dot: 'error',
    badge: 'danger',
  },
  refused: { label: 'Refused, nothing changed', short: 'Refused', dot: 'off', badge: 'gray' },
  build_failed: {
    label: 'Build failed, nothing changed',
    short: 'Build failed',
    dot: 'error',
    badge: 'danger',
  },
  failed: { label: 'Failed', short: 'Failed', dot: 'error', badge: 'danger' },
  interrupted: {
    label: 'otto restarted mid-deploy',
    short: 'Interrupted',
    dot: 'warn',
    badge: 'warn',
  },
};

/** The short commit hash in a `main-<hash>` tag. */
export function shortTag(tag: string): string {
  return tag.startsWith('main-') ? `main-${tag.slice(5, 12)}` : tag;
}

/** A release published before a moment, both as GitHub writes times. */
function isOlder(release: Release, than: string): boolean {
  return !!release.published_at && release.published_at < than;
}

/**
 * The server built what runs now, and no release came after. A build takes
 * main's newest commit, so releases from before it are older.
 */
function builtNewer(app: AppView): boolean {
  return (
    !!app.built_at &&
    !!app.latest &&
    app.current !== app.latest.tag &&
    isOlder(app.latest, app.built_at)
  );
}

/** Where an app stands, for its badge. */
export function standing(app: AppView): { label: string; color: string } {
  if (app.last_deploy?.status === 'running') return { label: 'Deploying', color: 'info' };
  if (!app.latest)
    return app.built_at
      ? { label: 'Built on the server', color: 'ok' }
      : { label: 'No releases yet', color: 'gray' };
  if (!app.current) return { label: 'Running version not known yet', color: 'gray' };
  if (builtNewer(app)) return { label: 'Built on the server', color: 'ok' };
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
  if (at < 0) return (app.built_at && app.releases.find((r) => isOlder(r, app.built_at!))) || null;
  return app.releases[at + 1] ?? null;
}

/** What a deploy of this release does, for the question before it starts. */
export function whatHappens(app: AppView, release: Release): string {
  return release.site
    ? `otto puts the new files beside the old ones, switches ${app.name} over and loads its homepage. Nothing stops, and the old files go back by themselves if the homepage doesn't load.`
    : `${app.name} stops for a few seconds while its binary is swapped. otto backs up the binary and database first and puts them back by itself if the new one doesn't come up healthy.`;
}

/** What building on the server does. */
export function whatBuildingDoes(app: AppView): string {
  return `The server builds the newest commit on ${app.name}'s main branch, which takes a minute or so, then puts it live like a release. If the build fails, nothing changes.`;
}

/** Whether Deploy latest has anything to do. */
export function canDeployLatest(app: AppView): boolean {
  return !!app.latest && app.current !== app.latest.tag && !builtNewer(app);
}

/** Whether a release is older than what runs, so putting it live is a rollback. */
export function isBefore(app: AppView, release: Release): boolean {
  if (!app.current) return false;
  const [at, now] = [release.tag, app.current].map((tag) => app.releases.findIndex((r) => r.tag === tag));
  if (now! >= 0) return at! > now!;
  return !!app.built_at && isOlder(release, app.built_at);
}

/** What a deploy did, before its release: "slate **back to** main-90aac0b". */
export const VERB: Record<DeployKind, string> = { deploy: 'to', rollback: 'back to', build: 'built here, to' };

/** What a deploy that didn't work means, for the top of its page. */
export function whatWentWrong(d: Deploy): { title: string; text: string } | null {
  const before = d.previous ? shortTag(d.previous) : 'what it ran before';
  switch (d.status) {
    case 'rolled_back':
      return {
        title: `${d.app} is running ${before} again`,
        text: "The new build didn't come up, so otto put the old one back. The reason is near the end of the log.",
      };
    case 'broken':
      return {
        title: `Look at ${d.app} on the server now`,
        text: `The new build didn't come up, and putting ${before} back failed too. The end of the log says where it stopped.`,
      };
    case 'refused':
      return { title: 'Nothing changed', text: 'The install stopped before it touched anything. The log says why.' };
    case 'build_failed':
      return { title: 'Nothing changed', text: `The build failed, so ${d.app} is as it was. The log says why.` };
    case 'failed':
    case 'interrupted':
      return {
        title: `Check ${d.app} on the server`,
        text: "otto didn't hear how this one ended. The log has what it saw.",
      };
    default:
      return null;
  }
}

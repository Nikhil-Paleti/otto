// Words and colours for what otto shows about an app and its deploys.
import type { AppView, Deploy, DeployKind, DeployStatus, Release } from './types';

/** `short` is for a row, where the app's name needs the room on a phone. */
export const STATUS: Record<
  DeployStatus,
  { label: string; short: string; badge: 'info' | 'ok' | 'warn' | 'danger' | 'gray' }
> = {
  building: { label: 'Building on GitHub', short: 'Building', badge: 'info' },
  running: { label: 'Deploying', short: 'Deploying', badge: 'info' },
  ok: { label: 'Deployed', short: 'Deployed', badge: 'ok' },
  rolled_back: { label: 'Rolled back by itself', short: 'Rolled back', badge: 'warn' },
  broken: {
    label: "Failed, couldn't roll back",
    short: "Couldn't roll back",
    badge: 'danger',
  },
  refused: { label: 'Refused, nothing changed', short: 'Refused', badge: 'gray' },
  build_failed: {
    label: 'Build failed, nothing changed',
    short: 'Build failed',
    badge: 'danger',
  },
  failed: { label: 'Failed', short: 'Failed', badge: 'danger' },
  interrupted: {
    label: 'otto restarted mid-deploy',
    short: 'Interrupted',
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

/** GitHub builds it or the server installs it: it isn't over. */
export const underWay = (d: Deploy): boolean => d.status === 'building' || d.status === 'running';

/** The groups Overview puts apps in, in order. */
export type Group = 'now' | 'look' | 'ready' | 'ok';

export interface Standing {
  label: string;
  /** Its badge's color. */
  color: 'info' | 'warn' | 'danger' | 'ok' | 'gray';
  group: Group;
}

/**
 * The app's last deploy went wrong, and nothing has changed since: no newer
 * release or commit is out. One that left the app broken counts until the
 * next deploy.
 */
export function wentWrong(app: AppView): Deploy | null {
  const d = app.last_deploy;
  if (!d || d.status === 'ok' || underWay(d)) return null;
  if (d.status === 'broken') return d;
  const after = (tag?: string, at?: string | null) => tag !== d.release && !!at && Date.parse(at) > d.started_at;
  const newer = after(app.latest?.tag, app.latest?.published_at) || after(app.main?.tag, app.main?.committed_at);
  // A rollback that didn't work leaves the app on the build it had.
  const settled = d.kind === 'rollback' && (d.status === 'rolled_back' || d.status === 'refused');
  return newer || settled ? null : d;
}

/** Where an app stands: its badge, and its group on Overview. */
export function standing(app: AppView): Standing {
  if (app.last_deploy && underWay(app.last_deploy)) return { label: STATUS[app.last_deploy.status].short, color: 'info', group: 'now' };
  if (app.private && !app.token_saved) return { label: 'Needs a token', color: 'warn', group: 'look' };
  const wrong = wentWrong(app);
  if (wrong) {
    const { short, badge } = STATUS[wrong.status];
    return { label: short, color: badge, group: 'look' };
  }
  if (app.check_error) return { label: "Can't check GitHub", color: 'warn', group: 'look' };
  const { main, latest } = app;
  if (main?.running === 'newest') return { label: 'Up to date', color: 'ok', group: 'ok' };
  // Unless that commit has a release, which goes in without a build.
  if (main?.running && main.tag !== latest?.tag) {
    return { label: main.running === 'older' ? 'New commits' : 'Differs from main', color: 'info', group: 'ready' };
  }
  if (!app.latest) {
    if (app.built_at) return { label: 'Built on the server', color: 'ok', group: 'ok' };
    if (app.can_build && !app.current) return { label: 'Not built yet', color: 'gray', group: 'ready' };
    return { label: 'No releases yet', color: 'gray', group: 'look' };
  }
  if (!app.current) return { label: 'Not known yet', color: 'gray', group: 'ready' };
  if (builtNewer(app)) return { label: 'Built on the server', color: 'ok', group: 'ok' };
  if (app.current === app.latest.tag) return { label: 'Up to date', color: 'ok', group: 'ok' };
  return { label: 'Update ready', color: 'info', group: 'ready' };
}

/** Whether the next thing to put live is a build of main's newest commit. */
export function needsBuild(app: AppView): boolean {
  return ['New commits', 'Differs from main', 'Not built yet'].includes(standing(app).label);
}

/** Whether a release is older than what runs, so putting it live is a rollback. */
export function isBefore(app: AppView, release: Release): boolean {
  if (!app.current) return false;
  const [at, now] = [release.tag, app.current].map((tag) => app.releases.findIndex((r) => r.tag === tag));
  if (now! >= 0) return at! > now!;
  return !!app.built_at && isOlder(release, app.built_at);
}

/** How many builds are newer than what runs. */
export function newerBuilds(app: AppView): number {
  return standing(app).label === 'Update ready' ? app.releases.filter((r) => r.tag !== app.current && !isBefore(app, r)).length : 0;
}

/** What a deploy did, before its release: "slate **back to** main-90aac0b". */
export const VERB: Record<DeployKind, string> = { deploy: 'to', rollback: 'back to', build: 'built here, to' };

/** What an app that otto hasn't deployed yet still needs. */
export function whatsLeft(app: AppView): string {
  if (app.added === 'site') return `Not live yet. Point ${app.shown_name} at this server in your DNS settings, then deploy it.`;
  if (app.added === 'app') return 'Not known yet. Do its first install on the server by hand, then deploy it here.';
  return 'Not known yet. otto knows after its first deploy.';
}

/** A new site's first deploy also restarts Caddy (deploy/otto-install). */
function joining(app: AppView): string {
  return app.added === 'site' && !app.current ? ' This first time otto also adds it to Caddy, so every site on the server stops for a moment.' : '';
}

/** What a deploy of this release does, for the question before it starts. */
export function whatHappens(app: AppView, release: Release): string {
  return release.site
    ? `otto puts the new files beside the old ones, switches ${app.shown_name} over and loads its homepage. Nothing stops, and the old files go back by themselves if the homepage doesn't load.${joining(app)}`
    : `${app.shown_name} stops for a few seconds while its binary is swapped. otto backs up the binary and database first and puts them back by itself if the new one doesn't come up healthy.`;
}

/** What building on the server does. */
export function whatBuildingDoes(app: AppView): string {
  return `The server builds the newest commit on ${app.shown_name}'s main branch, which takes a minute or so, then puts it live like a release. If the build fails, nothing changes.${joining(app)}`;
}

/** What having GitHub build it does. */
export function whatGithubBuildDoes(app: AppView): string {
  return `GitHub checks and builds the newest commit on ${app.shown_name}'s main branch, which takes a few minutes. Then otto deploys it: ${app.shown_name} stops for a few seconds, and the old version goes back by itself if the new one doesn't come up healthy. If the build fails, nothing changes.`;
}

/**
 * Whether Deploy latest has anything to do. Where otto knows main, only a
 * release of its newest commit counts.
 */
export function canDeployLatest(app: AppView): boolean {
  if (app.main?.running && app.main.tag !== app.latest?.tag) return false;
  return !!app.latest && app.current !== app.latest.tag && !builtNewer(app);
}

/** What a deploy of `app` that didn't work means, for the top of its page. */
export function whatWentWrong(d: Deploy, app: string): { title: string; text: string } | null {
  const before = d.previous ? shortTag(d.previous) : 'what it ran before';
  switch (d.status) {
    case 'rolled_back':
      return {
        title: `${app} is running ${before} again`,
        text: "The new build didn't come up, so otto put the old one back. The reason is near the end of the log.",
      };
    case 'broken':
      return {
        title: `Look at ${app} on the server now`,
        text: `The new build didn't come up, and putting ${before} back failed too. The end of the log says where it stopped.`,
      };
    case 'refused':
      return { title: 'Nothing changed', text: 'The install stopped before it touched anything. The log says why.' };
    case 'build_failed':
      return { title: 'Nothing changed', text: `The build failed, so ${app} is as it was. The log says why.` };
    case 'failed':
    case 'interrupted':
      return {
        title: `Check ${app} on the server`,
        text: "otto didn't hear how this one ended. The log has what it saw.",
      };
    default:
      return null;
  }
}

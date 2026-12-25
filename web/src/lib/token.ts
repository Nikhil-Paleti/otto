import type { AppView } from './types';

/**
 * GitHub's page for a new fine-grained token, filled in as far as GitHub
 * lets a link: a name, the owner, a year, and Contents read-only. Which
 * repositories it reads has to be picked there.
 */
export function newTokenUrl(app: Pick<AppView, 'shown_name' | 'repo'>): string {
  const q = new URLSearchParams({
    name: `otto ${app.shown_name}`,
    description: `otto reads ${app.shown_name} with this`,
    target_name: app.repo.split('/')[0] ?? '',
    expires_in: '365',
    contents: 'read',
  });
  return `https://github.com/settings/personal-access-tokens/new?${q}`;
}

/** The same for the token that starts builds: Actions read and write, and nothing else. */
export function newBuildTokenUrl(repo?: string): string {
  const q = new URLSearchParams({
    name: 'otto builds',
    description: 'otto starts builds with this',
    expires_in: '365',
    actions: 'write',
  });
  const owner = repo?.split('/')[0];
  if (owner) q.set('target_name', owner);
  return `https://github.com/settings/personal-access-tokens/new?${q}`;
}

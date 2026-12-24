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

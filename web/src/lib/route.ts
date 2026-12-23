// otto's pages and their addresses. otto's server answers every one of them
// with the app (src/web.rs), so a reload or a copied link opens the same page.

export const SECTIONS = ['apps', 'github', 'deploys', 'theme', 'agents', 'about'] as const;
export type SettingsSection = (typeof SECTIONS)[number];

export type Route =
  | { page: 'overview' }
  | { page: 'app'; app: string }
  /** Every deploy, or one app's. */
  | { page: 'deploys'; app?: string }
  | { page: 'deploy'; id: number }
  | { page: 'settings'; section: SettingsSection };

const isSection = (s: string | undefined): s is SettingsSection =>
  (SECTIONS as readonly (string | undefined)[]).includes(s);

/** The page at an address; Overview for one that isn't otto's. */
export function routeOf(url: Pick<URL, 'pathname' | 'searchParams'>): Route {
  const [page, rest, more] = url.pathname.split('/').slice(1);
  if (more) return { page: 'overview' };
  if (page === 'apps' && rest) return { page: 'app', app: rest };
  if (page === 'deploys') {
    if (!rest) return { page: 'deploys', app: url.searchParams.get('app') ?? undefined };
    if (/^[1-9]\d*$/.test(rest)) return { page: 'deploy', id: +rest };
  }
  if (page === 'settings') return { page: 'settings', section: isSection(rest) ? rest : 'apps' };
  return { page: 'overview' };
}

/** A page's address. */
export function pathTo(route: Route): string {
  switch (route.page) {
    case 'overview':
      return '/';
    case 'app':
      return `/apps/${route.app}`;
    case 'deploys':
      return route.app ? `/deploys?app=${route.app}` : '/deploys';
    case 'deploy':
      return `/deploys/${route.id}`;
    case 'settings':
      return `/settings/${route.section}`;
  }
}

/** How far in a page is: opening a deeper one slides in, leaving it slides back. */
export function depthOf(route: Route): number {
  return route.page === 'deploy' ? 2 : route.page === 'app' ? 1 : 0;
}

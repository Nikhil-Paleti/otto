// Moves between otto's pages, keeping the address bar and the browser's
// history on the page that shows.

import { pageTransition } from 'mica';
import { depthOf, pathTo, routeOf, type Route } from './route';

/** What each history entry keeps: how many of otto's own came before it. */
type Entry = { otto?: number } | null;

export class Router {
  route = $state.raw<Route>(routeOf(new URL(location.href)));

  /** Opens a page. */
  go(to: Route): void {
    const path = pathTo(to);
    if (path === location.pathname + location.search) return;
    const before = (history.state as Entry)?.otto ?? 0;
    this.#move(to, () => history.pushState({ otto: before + 1 }, '', path));
  }

  /** Shows a page in place of this one, so Back skips this one. */
  swap(to: Route): void {
    history.replaceState(history.state, '', pathTo(to));
    this.route = to;
  }

  /** Back to the page before; to `instead` when this one was opened first. */
  leave(instead: Route): void {
    if ((history.state as Entry)?.otto) history.back();
    else this.#move(instead, () => history.replaceState(null, '', pathTo(instead)));
  }

  /** The browser's own Back and Forward, and a phone's swipe. */
  onpopstate = (): void => this.#move(routeOf(new URL(location.href)), () => {});

  /** A link to one of otto's pages opens it here, unless he asked for a new tab. */
  onclick = (e: MouseEvent): void => {
    if (e.defaultPrevented || e.button || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    const link = (e.target as Element).closest?.<HTMLAnchorElement>('a[href^="/"]');
    if (!link || link.target) return;
    e.preventDefault();
    this.go(routeOf(new URL(link.href)));
  };

  #move(to: Route, address: () => void): void {
    const change = () => {
      address();
      this.route = to;
    };
    const by = depthOf(to) - depthOf(this.route);
    if (by) void pageTransition(by > 0 ? 'forward' : 'backward', change);
    else change();
  }
}

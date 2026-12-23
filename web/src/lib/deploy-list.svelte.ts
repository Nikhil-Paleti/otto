// The history of one app or all of them, newest first, a page at a time.

import { api } from './api';
import type { Otto } from './otto.svelte';
import type { Deploy } from './types';

const PAGE = 30;

/** Newer deploys over the ones already here, by id. */
export function merged(fresh: Deploy[], list: Deploy[]): Deploy[] {
  const oldest = fresh.at(-1)?.id ?? Infinity;
  return [...fresh, ...list.filter((d) => d.id < oldest)];
}

export class DeployList {
  /** Null until they first arrive. */
  list = $state.raw<Deploy[] | null>(null);
  /** Older ones may be left. */
  more = $state(false);
  loading = $state(false);

  constructor(
    private otto: Otto,
    readonly app?: string,
  ) {}

  /** The newest ones, over what's here. */
  async load(): Promise<void> {
    try {
      const fresh = await api.history(PAGE, { app: this.app });
      const first = this.list === null;
      this.list = merged(fresh, this.list ?? []);
      if (first) this.more = fresh.length === PAGE;
    } catch (e) {
      // The page already says when otto doesn't answer.
      this.otto.said(e);
    }
  }

  async older(): Promise<void> {
    this.loading = true;
    try {
      const old = await api.history(PAGE, { app: this.app, before: this.list?.at(-1)?.id });
      this.list = [...(this.list ?? []), ...old];
      this.more = old.length === PAGE;
    } catch (e) {
      this.otto.complain(e);
    } finally {
      this.loading = false;
    }
  }
}

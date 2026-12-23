// What every page shows: the apps and the newest deploys, kept fresh from
// otto's API.

import { toast } from 'mica';
import { api, ApiError } from './api';
import type { Router } from './router.svelte';
import type { AppView, Config, Deploy } from './types';

/** How many of the newest deploys every page has at hand. */
const RECENT = 30;

export class Otto {
  /** Null until they first arrive. */
  apps = $state.raw<AppView[] | null>(null);
  deploys = $state.raw<Deploy[]>([]);
  config = $state.raw<Config | null>(null);
  /** Why the last look at otto didn't work. */
  problem = $state<string | null>(null);
  signedOut = $state(false);
  /** Asking GitHub about every app now. */
  checking = $state(false);
  /** The time, as of the last look. */
  now = $state(Date.now());

  /** The deploy that's running: only one runs at a time. */
  running = $derived(this.deploys.find((d) => d.status === 'running') ?? null);
  /** When GitHub was last asked about the app it was asked about longest ago. */
  checkedAt = $derived.by(() => {
    const times = (this.apps ?? []).flatMap((a) => a.checked_at ?? []);
    return times.length ? Math.min(...times) : null;
  });

  constructor(readonly router: Router) {}

  app(name: string): AppView | undefined {
    return this.apps?.find((a) => a.name === name);
  }

  /** What went wrong, in words; a sign-in that ran out shows on the whole page. */
  said(e: unknown): string {
    if (e instanceof ApiError && e.status === 401) this.signedOut = true;
    return e instanceof Error ? e.message : String(e);
  }

  complain(e: unknown): void {
    toast(this.said(e), { tone: 'problem' });
  }

  async load(): Promise<void> {
    try {
      const [apps, deploys] = await Promise.all([api.apps(), api.history(RECENT)]);
      this.apps = apps;
      this.deploys = deploys;
      this.problem = null;
    } catch (e) {
      this.problem = this.said(e);
    }
    this.now = Date.now();
  }

  /** What doesn't change on its own: asked for once. */
  async start(): Promise<void> {
    void this.load();
    try {
      this.config = await api.config();
    } catch {
      // Only the way to sign out is missing.
    }
  }

  /** Puts in an app as the API just answered with it. */
  put(fresh: AppView): void {
    this.apps = this.apps?.map((a) => (a.name === fresh.name ? fresh : a)) ?? null;
  }

  /** Asks GitHub about every app now. */
  async check(): Promise<void> {
    this.checking = true;
    try {
      const fresh = await Promise.all((this.apps ?? []).map((a) => api.refresh(a.name)));
      for (const app of fresh) this.put(app);
      this.now = Date.now();
      // One without its token already says so.
      const failed = fresh.find((a) => a.check_error && !(a.private && !a.token_saved));
      if (failed) toast(failed.check_error!, { tone: 'problem' });
    } catch (e) {
      this.complain(e);
    } finally {
      this.checking = false;
    }
  }
}

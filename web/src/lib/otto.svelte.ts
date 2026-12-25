// What every page shows and does: the apps, the newest deploys and the
// settings, kept fresh from otto's API, and starting a deploy.

import { toast } from 'mica';
import { api, ApiError } from './api';
import type { Router } from './router.svelte';
import { shortTag, STATUS, underWay } from './status';
import type { AppView, Config, Deploy, Release, Settings } from './types';

/** A deploy waiting for his yes: a release to put live, or a build. */
export type Asked = { app: AppView; release: Release | null };

/** How many of the newest deploys every page has at hand. */
const RECENT = 30;

export class Otto {
  /** Null until they first arrive. */
  apps = $state.raw<AppView[] | null>(null);
  deploys = $state.raw<Deploy[]>([]);
  settings = $state.raw<Settings | null>(null);
  config = $state.raw<Config | null>(null);
  /** Whether otto has the token that starts builds; null until it says. */
  buildToken = $state<boolean | null>(null);
  user = $state<string | null>(null);
  /** Why the last look at otto didn't work. */
  problem = $state<string | null>(null);
  signedOut = $state(false);
  /** Asking GitHub about every app now. */
  checking = $state(false);
  asked = $state.raw<Asked | null>(null);
  /** The form for a new website or app is open. */
  adding = $state(false);
  /** The time, as of the last look. */
  now = $state(Date.now());

  /** The deploy that's running: only one runs at a time. */
  running = $derived(this.deploys.find((d) => d.status === 'running') ?? null);
  /** What's under way: that one, or else one that GitHub builds. */
  busy = $derived(this.running ?? this.deploys.find(underWay) ?? null);
  /** When GitHub was last asked about the app it was asked about longest ago. */
  checkedAt = $derived.by(() => {
    const times = (this.apps ?? []).flatMap((a) => a.checked_at ?? []);
    return times.length ? Math.min(...times) : null;
  });

  constructor(readonly router: Router) {}

  app(name: string): AppView | undefined {
    return this.apps?.find((a) => a.name === name);
  }

  /** What to call the app a deploy names. */
  shown(name: string): string {
    return this.app(name)?.shown_name ?? name;
  }

  /** Nothing else can go into an app now: a deploy runs, or GitHub builds this one. */
  blocked(app: AppView): boolean {
    return !!this.running || app.last_deploy?.status === 'building';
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
    const [config, me, settings, token] = await Promise.allSettled([
      api.config(),
      api.me(),
      api.settings(),
      api.build_token(),
    ]);
    if (config.status === 'fulfilled') this.config = config.value;
    if (me.status === 'fulfilled') this.user = me.value.user;
    if (settings.status === 'fulfilled') this.settings = settings.value;
    if (token.status === 'fulfilled') this.buildToken = token.value.saved;
  }

  /** Puts in an app as the API just answered with it. */
  put(fresh: AppView): void {
    this.apps = this.apps?.map((a) => (a.name === fresh.name ? fresh : a)) ?? null;
  }

  /** The build token was saved or removed, which changes what every app can do. */
  keepBuildToken({ saved }: { saved: boolean }): void {
    this.buildToken = saved;
    void this.load();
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

  /** Changes settings; what the page shows follows otto's answer. */
  async set(change: Partial<Settings>): Promise<void> {
    try {
      this.settings = await api.set(change);
      if (change.builds_listed) await this.load();
    } catch (e) {
      this.complain(e);
    }
  }

  /** Puts a release live (or builds one, with none given), asking first unless he turned that off. */
  ask(app: AppView, release: Release | null): void {
    if (this.settings?.ask_before_deploy === false) void this.deploy({ app, release });
    else this.asked = { app, release };
  }

  /** Starts it and opens its page. */
  async deploy({ app, release }: Asked): Promise<void> {
    try {
      const { id } = await (release ? api.deploy(app.name, release.tag) : api.build(app.name));
      // First, so the question isn't over the page as it slides in.
      this.asked = null;
      this.router.go({ page: 'deploy', id });
      await this.load();
    } catch (e) {
      this.complain(e);
    }
  }

  /** A deploy he was watching came to its end. */
  finished(d: Deploy): void {
    const said = `${this.shown(d.app)} ${shortTag(d.release)}: ${STATUS[d.status].label.toLowerCase()}`;
    toast(said, { tone: d.status === 'ok' ? 'normal' : 'problem' });
    void this.load();
  }
}

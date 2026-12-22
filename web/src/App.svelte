<script lang="ts">
  // otto's one screen: each app with its Deploy and Rollback buttons, the
  // log of the deploy you're watching, and the history underneath.
  import { AppMark, Button, ConfirmDialog, EmptyState, PageHeader, SkeletonRows, toast, Toaster } from 'mica';
  import AppCard from './components/AppCard.svelte';
  import DeployLog from './components/DeployLog.svelte';
  import GithubToken from './components/GithubToken.svelte';
  import History from './components/History.svelte';
  import { api, ApiError } from './lib/api';
  import { shortTag, STATUS, whatBuildingDoes, whatHappens } from './lib/status';
  import type { AppView, Deploy, Release, TokenStatus } from './lib/types';

  let apps = $state<AppView[] | null>(null);
  let history = $state<Deploy[]>([]);
  let problem = $state<string | null>(null);
  let signedOut = $state(false);
  let signOutUrl = $state<string | null>(null);
  let watching = $state<number | null>(null);
  let refreshing = $state<string | null>(null);
  let token = $state<TokenStatus | null>(null);

  // A deploy or rollback waiting for a yes.
  let asking = $state<{ app: AppView; release: Release; kind: 'deploy' | 'rollback' } | null>(null);
  let confirmOpen = $state(false);
  // A build on the server waiting for a yes.
  let building = $state<AppView | null>(null);
  let buildOpen = $state(false);

  const busy = $derived(apps?.some((a) => a.last_deploy?.status === 'running') ?? false);

  function failed(e: unknown) {
    if (e instanceof ApiError && e.status === 401) signedOut = true;
    return e instanceof Error ? e.message : String(e);
  }

  async function load() {
    try {
      const [a, h] = await Promise.all([api.apps(), api.history()]);
      apps = a;
      history = h;
      problem = null;
    } catch (e) {
      problem = failed(e);
    }
  }

  void api.config().then(
    (c) => (signOutUrl = c.sign_out_url),
    () => {},
  );
  void api.token().then(
    (t) => (token = t),
    () => {},
  );
  void load();

  // Every 30 seconds, and every 3 while something runs.
  $effect(() => {
    const t = setInterval(load, busy ? 3000 : 30000);
    return () => clearInterval(t);
  });

  function onvisibilitychange() {
    if (document.visibilityState === 'visible') void load();
  }

  function ask(app: AppView, release: Release, kind: 'deploy' | 'rollback') {
    asking = { app, release, kind };
    confirmOpen = true;
  }

  async function start(ask: () => Promise<{ id: number }>) {
    try {
      const started = await ask();
      watching = started.id;
      await load();
    } catch (e) {
      toast(failed(e), { tone: 'problem' });
    }
  }

  function askBuild(app: AppView) {
    building = app;
    buildOpen = true;
  }

  async function refresh(app: AppView) {
    refreshing = app.name;
    try {
      const fresh = await api.refresh(app.name);
      apps = apps?.map((a) => (a.name === fresh.name ? fresh : a)) ?? null;
      if (fresh.check_error) toast(fresh.check_error, { tone: 'problem' });
    } catch (e) {
      toast(failed(e), { tone: 'problem' });
    } finally {
      refreshing = null;
    }
  }

  function finished(d: Deploy) {
    const said = `${d.app} ${shortTag(d.release)}: ${STATUS[d.status].label.toLowerCase()}`;
    toast(said, { tone: d.status === 'ok' ? 'normal' : 'problem' });
    void load();
  }
</script>

<svelte:document {onvisibilitychange} />

<main>
  <PageHeader title="otto" description="Deploy the newest build of your apps.">
    {#snippet icon()}<AppMark name="otto" src="/mark.svg" color="#0090ff" size={24} decorative />{/snippet}
    {#snippet actions()}
      {#if signOutUrl}<Button variant="ghost" href={signOutUrl}>Sign out</Button>{/if}
    {/snippet}
  </PageHeader>

  <div class="content">
    {#if signedOut}
      <EmptyState title="You're signed out">
        {#snippet action()}<Button onclick={() => location.reload()}>Sign in again</Button>{/snippet}
      </EmptyState>
    {:else if apps === null}
      {#if problem}
        <EmptyState title="otto isn't answering" description={problem}>
          {#snippet action()}<Button onclick={load}>Try again</Button>{/snippet}
        </EmptyState>
      {:else}
        <SkeletonRows count={4} label="Loading apps" />
      {/if}
    {:else}
      <section class="apps">
        {#each apps as app (app.name)}
          <AppCard {app} {busy} refreshing={refreshing === app.name} ondeploy={ask} onbuild={askBuild} onrefresh={refresh} onopen={(id) => (watching = id)} />
        {/each}
      </section>

      {#if watching !== null}
        <DeployLog id={watching} onclose={() => (watching = null)} onfinished={finished} />
      {/if}

      {#if token?.apps.length}
        <GithubToken
          status={token}
          onchange={(t) => {
            token = t;
            void load();
          }}
        />
      {/if}

      <History deploys={history} selected={watching} onopen={(id) => (watching = id)} />
    {/if}
  </div>
</main>

{#if asking}
  <ConfirmDialog
    bind:open={confirmOpen}
    title={asking.kind === 'rollback'
      ? `Roll ${asking.app.name} back to ${shortTag(asking.release.tag)}?`
      : `Deploy ${shortTag(asking.release.tag)} to ${asking.app.name}?`}
    description={whatHappens(asking.app, asking.release)}
    confirm={asking.kind === 'rollback' ? 'Roll back' : 'Deploy'}
    tone="primary"
    onconfirm={() => start(() => api.deploy(asking!.app.name, asking!.release.tag))}
  />
{/if}

{#if building}
  <ConfirmDialog
    bind:open={buildOpen}
    title={`Build ${building.name} on the server and deploy it?`}
    description={whatBuildingDoes(building)}
    confirm="Build and deploy"
    tone="primary"
    onconfirm={() => start(() => api.build(building!.name))}
  />
{/if}

<Toaster />

<style>
  /* The header has side padding of its own; the rest gets the same, so
     cards, log and history start where the title does. */
  main {
    max-width: var(--page-width);
    margin: 0 auto;
    padding-bottom: calc(var(--mica-space-8) + env(safe-area-inset-bottom));
  }
  .content {
    display: flex;
    flex-direction: column;
    gap: var(--mica-space-6);
    padding: var(--mica-space-2) var(--mica-space-4) 0;
  }
  .apps {
    display: flex;
    flex-direction: column;
    gap: var(--mica-space-4);
  }
</style>

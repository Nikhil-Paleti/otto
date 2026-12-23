<script lang="ts">
  // Each app with its Deploy and Rollback buttons, the log of the deploy
  // you're watching, and the history underneath.
  import { Button, ConfirmDialog, PageHeader, toast } from 'mica';
  import { api } from '../lib/api';
  import type { Otto } from '../lib/otto.svelte';
  import { shortTag, STATUS, whatBuildingDoes, whatHappens } from '../lib/status';
  import type { AppView, Deploy, Release } from '../lib/types';
  import AppCard from './AppCard.svelte';
  import DeployLog from './DeployLog.svelte';
  import GithubToken from './GithubToken.svelte';
  import History from './History.svelte';

  let { otto }: { otto: Otto } = $props();
  const apps = $derived(otto.apps ?? []);
  const signOutUrl = $derived(otto.config?.sign_out_url);

  let watching = $state<number | null>(null);
  let refreshing = $state<string | null>(null);

  // A deploy or rollback waiting for a yes.
  let asking = $state<{ app: AppView; release: Release; kind: 'deploy' | 'rollback' } | null>(null);
  let confirmOpen = $state(false);
  // A build on the server waiting for a yes.
  let building = $state<AppView | null>(null);
  let buildOpen = $state(false);

  const busy = $derived(!!otto.running);

  function ask(app: AppView, release: Release, kind: 'deploy' | 'rollback') {
    asking = { app, release, kind };
    confirmOpen = true;
  }

  async function start(ask: () => Promise<{ id: number }>) {
    try {
      const started = await ask();
      watching = started.id;
      await otto.load();
    } catch (e) {
      otto.complain(e);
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
      otto.put(fresh);
      if (fresh.check_error) toast(fresh.check_error, { tone: 'problem' });
    } catch (e) {
      otto.complain(e);
    } finally {
      refreshing = null;
    }
  }

  function finished(d: Deploy) {
    const said = `${d.app} ${shortTag(d.release)}: ${STATUS[d.status].label.toLowerCase()}`;
    toast(said, { tone: d.status === 'ok' ? 'normal' : 'problem' });
    void otto.load();
  }
</script>

<main class="otto-page" aria-label="Overview">
  <PageHeader title="Overview" sticky>
    {#snippet actions()}
      {#if signOutUrl}<Button variant="ghost" href={signOutUrl}>Sign out</Button>{/if}
    {/snippet}
  </PageHeader>

  <div class="otto-body">
    {#each apps as app (app.name)}
      <AppCard {app} {busy} refreshing={refreshing === app.name} ondeploy={ask} onbuild={askBuild} onrefresh={refresh} onopen={(id) => (watching = id)} />
    {/each}

    {#if watching !== null}
      <DeployLog id={watching} onclose={() => (watching = null)} onfinished={finished} />
    {/if}

    {#each apps.filter((a) => a.private) as app (app.name)}
      <GithubToken {app} onchange={() => otto.load()} />
    {/each}

    <History deploys={otto.deploys} selected={watching} onopen={(id) => (watching = id)} />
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

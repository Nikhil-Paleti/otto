<script lang="ts">
  // Each app with its Deploy and Rollback buttons, and the history underneath.
  import { Button, PageHeader, toast } from 'mica';
  import { api } from '../lib/api';
  import type { Otto } from '../lib/otto.svelte';
  import type { AppView } from '../lib/types';
  import AppCard from './AppCard.svelte';
  import GithubToken from './GithubToken.svelte';
  import History from './History.svelte';

  let { otto }: { otto: Otto } = $props();
  const apps = $derived(otto.apps ?? []);
  const signOutUrl = $derived(otto.config?.sign_out_url);

  let refreshing = $state<string | null>(null);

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
</script>

<main class="otto-page" aria-label="Overview">
  <PageHeader title="Overview" sticky>
    {#snippet actions()}
      {#if signOutUrl}<Button variant="ghost" href={signOutUrl}>Sign out</Button>{/if}
    {/snippet}
  </PageHeader>

  <div class="otto-body">
    {#each apps as app (app.name)}
      <AppCard {app} busy={!!otto.running} refreshing={refreshing === app.name} ondeploy={(a, release) => otto.ask(a, release)} onbuild={(a) => otto.ask(a, null)} onrefresh={refresh} />
    {/each}

    {#each apps.filter((a) => a.private) as app (app.name)}
      <GithubToken {app} onchange={() => otto.load()} />
    {/each}

    <History deploys={otto.deploys} />
  </div>
</main>

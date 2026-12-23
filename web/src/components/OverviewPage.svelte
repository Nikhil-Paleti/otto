<script lang="ts">
  // Every app, grouped by what it needs from him, and the newest deploys.
  import { Button, ListGroup, PageHeader } from 'mica';
  import type { Otto } from '../lib/otto.svelte';
  import { standing, type Group } from '../lib/status';
  import AppCard from './AppCard.svelte';
  import DeployRow from './DeployRow.svelte';
  import GithubToken from './GithubToken.svelte';

  let { otto }: { otto: Otto } = $props();

  const GROUPS: { group: Group; title: string; counted: boolean }[] = [
    { group: 'now', title: 'Deploying now', counted: false },
    { group: 'look', title: 'Needs a look', counted: true },
    { group: 'ready', title: 'Ready to deploy', counted: true },
    { group: 'ok', title: 'Up to date', counted: true },
  ];
  const signOutUrl = $derived(otto.config?.sign_out_url);
  const newest = $derived(otto.deploys.slice(0, 3));
</script>

<main class="otto-page" aria-label="Overview">
  <PageHeader title="Overview" sticky>
    {#snippet actions()}
      {#if signOutUrl}<Button variant="ghost" href={signOutUrl}>Sign out</Button>{/if}
    {/snippet}
  </PageHeader>
  <div class="otto-body">
    {#each GROUPS as { group, title, counted } (group)}
      {@const apps = (otto.apps ?? []).filter((a) => standing(a).group === group)}
      {#if apps.length}
        <ListGroup {title} count={counted ? apps.length : undefined} collapsible={false}>
          {#each apps as app (app.name)}<AppCard {otto} {app} />{/each}
        </ListGroup>
      {/if}
    {/each}
    {#if newest.length}
      <ListGroup title="Latest deploys" collapsible={false}>
        {#snippet actions()}<Button variant="ghost" size="sm" href="/deploys">See all</Button>{/snippet}
        {#each newest as deploy (deploy.id)}<DeployRow {otto} {deploy} day />{/each}
      </ListGroup>
    {/if}
    {#each (otto.apps ?? []).filter((a) => a.private) as app (app.name)}
      <GithubToken {app} onchange={() => otto.load()} />
    {/each}
  </div>
</main>

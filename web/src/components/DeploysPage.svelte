<script lang="ts">
  // The whole history, by day, for every app or one of them.
  import { PageHeader, SegmentedControl, Select } from 'mica';
  import { DeployList } from '../lib/deploy-list.svelte';
  import type { Otto } from '../lib/otto.svelte';
  import History from './History.svelte';

  let { otto, app, phone }: { otto: Otto; app: string | undefined; phone: boolean } = $props();

  const options = $derived([{ value: '', label: 'All' }, ...(otto.apps ?? []).map((a) => ({ value: a.name, label: a.shown_name }))]);
  const history = $derived(new DeployList(otto, app));
  $effect(() => {
    void otto.deploys;
    void history.load();
  });

  const choose = (name: string) => otto.router.swap({ page: 'deploys', app: name || undefined });
</script>

<main class="otto-page" aria-label="Deploys">
  <PageHeader title="Deploys" sticky>
    {#snippet below()}
      <!-- A phone has no room for every app side by side. -->
      {#if phone}
        <Select label="App" size="sm" {options} value={app ?? ''} onchange={choose} />
      {:else}
        <SegmentedControl label="App" size="sm" {options} value={app ?? ''} onchange={choose} />
      {/if}
    {/snippet}
  </PageHeader>
  <div class="otto-body">
    <History {otto} {history} days />
  </div>
</main>

<script lang="ts">
  // otto on a phone: the page over three tabs, laid out as slate's phone is.
  // An app's page belongs to Overview and a deploy's to Deploys, where Back
  // goes.
  import { Button, Icon, Panel, TabBar, type IconName, type Tab } from 'mica';
  import type { Snippet } from 'svelte';
  import type { Otto } from '../lib/otto.svelte';

  let { otto, children }: { otto: Otto; children: Snippet } = $props();
  const page = $derived(otto.router.route.page);

  type At = 'overview' | 'deploys' | 'settings';
  const TABS: Tab<At>[] = [
    { value: 'overview', label: 'Overview' },
    { value: 'deploys', label: 'Deploys' },
    { value: 'settings', label: 'Settings' },
  ];
  const ICONS: Record<At, IconName> = { overview: 'home', deploys: 'clock', settings: 'settings' };
  const at = $derived<At>(page === 'app' ? 'overview' : page === 'deploy' ? 'deploys' : page);

  function show(tab: At) {
    otto.router.go(tab === 'settings' ? { page: tab, section: 'apps' } : { page: tab });
  }
</script>

<div class="phone mica-frame">
  <Panel element="div" padded={false} label="Page" class="page">
    <div class="screen" data-mica-page>
      {#if page === 'overview' || page === 'deploys'}
        <div class="top">
          <Button variant="ghost" size="lg" label="Check GitHub" loading={otto.checking} disabled={!otto.apps} onclick={() => otto.check()}>
            {#snippet icon()}<Icon name="refresh" />{/snippet}
          </Button>
        </div>
      {/if}
      <div class="body">{@render children()}</div>
    </div>
  </Panel>

  <TabBar tabs={TABS} value={at} onchange={show} label="Tabs">
    {#snippet icon(tab, selected)}<Icon name={ICONS[tab.value]} size="xl" filled={selected} />{/snippet}
  </TabBar>
</div>

<style>
  .phone {
    position: fixed;
    inset: 0;
  }

  .phone :global(.page) {
    flex: 1;
  }

  .screen {
    height: 100%;
    display: flex;
    flex-direction: column;
    padding-top: env(safe-area-inset-top);
  }

  .top {
    display: flex;
    justify-content: flex-end;
    padding: var(--mica-space-2) var(--mica-space-3);
  }

  /* The page fades out over its last stretch above the tab bar, so each
     page pads its scroller by --page-end to let the last row scroll clear. */
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    position: relative;
    --page-end: var(--mica-frame-fade);
  }
</style>

<script lang="ts">
  // The app window's left side, laid out as slate's is: the one button for
  // the whole app, the pages, and at the bottom what otto is doing.
  import { Button, Icon, NavItem, NavSection, Sidebar, StatusDot, formatRelative } from 'mica';
  import type { Otto } from '../lib/otto.svelte';

  let { otto }: { otto: Otto } = $props();
  const at = $derived(otto.router.route);
</script>

<Sidebar label="Sidebar">
  {#snippet header()}
    <Button class="check" loading={otto.checking} disabled={!otto.apps} onclick={() => otto.check()}>
      {#snippet icon()}<Icon name="refresh" />{/snippet}
      Check GitHub
    </Button>
  {/snippet}

  <NavSection label="Pages">
    <NavItem label="Overview" href="/" active={at.page === 'overview'}>
      {#snippet icon(active)}<Icon name="home" size="xl" filled={active} />{/snippet}
    </NavItem>
    <NavItem label="Deploys" href="/deploys" active={at.page === 'deploys' || at.page === 'deploy'}>
      {#snippet icon(active)}<Icon name="clock" size="xl" filled={active} />{/snippet}
    </NavItem>
  </NavSection>

  {#snippet footer()}
    <div class="foot">
      {#if otto.problem}
        <StatusDot size="sm" live state="warn" label="otto isn't answering" />
      {:else if otto.running}
        <StatusDot size="sm" live state="busy" label="Deploying {otto.running.app}" />
      {:else if otto.checkedAt}
        <StatusDot size="sm" live state="ok" label="Checked {formatRelative(otto.checkedAt, otto.now)}" />
      {:else}
        <StatusDot size="sm" live state="busy" label="Checking GitHub…" />
      {/if}
    </div>
  {/snippet}
</Sidebar>

<style>
  :global(.mica-sidebar .check) {
    width: 100%;
  }

  .foot {
    padding-left: var(--mica-space-4);
  }
</style>

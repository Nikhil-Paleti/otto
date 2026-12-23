<script lang="ts">
  // otto on a phone: the page under one button, laid out as slate's phone is.
  import { Button, Icon, Panel } from 'mica';
  import type { Snippet } from 'svelte';
  import type { Otto } from '../lib/otto.svelte';

  let { otto, children }: { otto: Otto; children: Snippet } = $props();
</script>

<div class="phone mica-frame">
  <Panel element="div" padded={false} label="Page" class="page">
    <div class="screen" data-mica-page>
      <div class="top">
        <Button variant="ghost" size="lg" label="Check GitHub" loading={otto.checking} disabled={!otto.apps} onclick={() => otto.check()}>
          {#snippet icon()}<Icon name="refresh" />{/snippet}
        </Button>
      </div>
      <div class="body">{@render children()}</div>
    </div>
  </Panel>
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

  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    position: relative;
    --page-end: env(safe-area-inset-bottom);
  }
</style>

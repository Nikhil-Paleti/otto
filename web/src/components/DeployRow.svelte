<script lang="ts">
  // One deploy in a list: what went where, when, and how it ended.
  import { Badge, ListRow } from 'mica';
  import type { Otto } from '../lib/otto.svelte';
  import { shortTag, STATUS, VERB } from '../lib/status';
  import type { Deploy } from '../lib/types';
  import { momentText, timeOfDay, tookText } from '../lib/when';

  let {
    otto,
    deploy: d,
    day = false,
    named = true,
  }: {
    otto: Otto;
    deploy: Deploy;
    /** Says the day too, where the list isn't grouped by it. */
    day?: boolean;
    /** Says which app, where the list isn't one app's. */
    named?: boolean;
  } = $props();
</script>

<ListRow class="wraps" href="/deploys/{d.id}">
  {#if named}{otto.shown(d.app)} <span class="quiet">{VERB[d.kind]}</span>{:else if d.kind !== 'deploy'}<span class="quiet">{VERB[d.kind]}</span>{/if}
  <span class="mono">{shortTag(d.release)}</span>
  {#snippet description()}
    {day ? momentText(d.started_at, otto.now) : timeOfDay(d.started_at)}{#if d.finished_at}, took {tookText(d.started_at, d.finished_at)}{/if}
  {/snippet}
  {#snippet end()}<Badge color={STATUS[d.status].badge}>{STATUS[d.status].short}</Badge>{/snippet}
</ListRow>

<style>
  .quiet {
    color: var(--mica-on-surface-variant);
  }
</style>

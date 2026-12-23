<script lang="ts">
  // What a deploy's install printed, line by line. Its steps stand out.
  import type { Line } from '../lib/types';

  interface Props {
    lines: Line[];
    /** The last thing to say under the lines: it's still going, or otto is restarting. */
    note?: string;
  }

  let { lines, note }: Props = $props();
</script>

<div class="log" role="log" aria-label="Log">
  {#each lines as line (line.seq)}
    {@const step = line.text.startsWith('==> ')}
    <div class:step>{step ? line.text.slice(4) : line.text}</div>
  {/each}
  {#if note}<div class="note">{note}</div>{/if}
</div>

<style>
  .log {
    border-radius: var(--mica-shape-large);
    background: var(--mica-list-item-container);
    padding: var(--mica-space-4);
    color: var(--mica-on-surface-variant);
    font: var(--mica-type-body-medium);
    font-family: var(--mica-font-mono);
    letter-spacing: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .step {
    color: var(--mica-on-surface);
    font-weight: var(--mica-weight-medium);
  }

  .step:not(:first-child) {
    margin-top: var(--mica-space-2);
  }

  .note {
    font-family: var(--mica-font-sans);
  }

  .note:not(:first-child) {
    margin-top: var(--mica-space-2);
  }
</style>

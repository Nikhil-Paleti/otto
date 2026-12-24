<script lang="ts">
  // What a deploy's install printed, line by line, in a box that scrolls by
  // itself. Its steps stand out.
  import { untrack } from 'svelte';
  import type { Line } from '../lib/types';

  interface Props {
    lines: Line[];
    /** The last thing to say under the lines: it's still going, or otto is restarting. */
    note?: string;
    /** Start at the newest line, not the first. */
    running: boolean;
  }

  let { lines, note, running }: Props = $props();

  let box: HTMLElement;
  /** Whether to keep to the newest line: until the reader scrolls up from it. */
  let follow = untrack(() => running);

  function onscroll() {
    follow = box.scrollHeight - box.scrollTop - box.clientHeight < 8;
  }

  $effect(() => {
    void [lines, note];
    if (follow) box.scrollTop = box.scrollHeight;
  });
</script>

<!-- Focusable, so that the arrow keys can scroll it. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div class="log" role="log" aria-label="Log" tabindex="0" bind:this={box} {onscroll}>
  {#each lines as line (line.seq)}
    {@const step = line.text.startsWith('==> ')}
    <div class:step>{step ? line.text.slice(4) : line.text}</div>
  {/each}
  {#if note}<div class="note">{note}</div>{/if}
</div>

<style>
  .log {
    overflow-y: auto;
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

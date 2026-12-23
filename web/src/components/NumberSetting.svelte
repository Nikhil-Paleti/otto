<script lang="ts">
  // A setting that's a whole number he types: it saves when the field loses
  // focus or on Enter, and says so when the number won't do.
  import { ListRow, TextField } from 'mica';
  import { wholeOf } from '../lib/settings';

  let {
    title,
    description: words,
    unit,
    range,
    value,
    onset,
  }: {
    title: string;
    description: string;
    /** After the number: "min". */
    unit: string;
    /** The least and the most the server takes. */
    range: readonly [number, number];
    value: number;
    onset: (value: number) => Promise<void>;
  } = $props();
  const [min, max] = $derived(range);

  // What he types, until it's saved: then the setting itself shows.
  let typed = $state<string | null>(null);
  const bad = $derived(typed !== null && wholeOf(typed, min, max) === null);

  let left = $state(true);
  async function save() {
    left = true;
    const n = typed === null ? null : wholeOf(typed, min, max);
    if (n === null) return;
    if (n !== value) await onset(n);
    typed = null;
  }
</script>

<ListRow>
  {title}
  {#snippet description()}
    {#if bad && left}<span role="alert">Use a whole number from {min} to {max}.</span>{:else}{words}{/if}
  {/snippet}
  {#snippet end()}
    <TextField
      size="sm"
      label={title}
      hideLabel
      inputmode="numeric"
      class="number"
      bind:value={() => typed ?? String(value), (text) => ((typed = String(text)), (left = false))}
      invalid={bad && left}
      onblur={save}
      onkeydown={(e: KeyboardEvent) => e.key === 'Enter' && save()}
    >
      {#snippet end()}{unit}{/snippet}
    </TextField>
  {/snippet}
</ListRow>

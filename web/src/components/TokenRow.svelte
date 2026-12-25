<script lang="ts">
  // A GitHub token otto keeps: paste it once, then replace or remove it. otto
  // never sends it back, so this only knows if there is one.
  import { Button, ConfirmDialog, ListRow, TextField } from 'mica';
  import type { Snippet } from 'svelte';
  import type { Otto } from '../lib/otto.svelte';

  interface Props {
    otto: Otto;
    title: string;
    saved: boolean;
    /** What it's for, or how to make one. */
    description: Snippet;
    save: (token: string) => Promise<void>;
    remove: () => Promise<void>;
    /** The question before it's removed, and what that means. */
    removing: { title: string; description: string };
  }

  let { otto, title, saved, description: words, save, remove, removing }: Props = $props();

  let editing = $state(false);
  let token = $state('');
  let problem = $state<string | undefined>();
  let saving = $state(false);
  let asking = $state(false);
  const open = $derived(editing || !saved);

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    saving = true;
    problem = undefined;
    try {
      await save(token);
      editing = false;
    } catch (e) {
      problem = otto.said(e);
    } finally {
      token = '';
      saving = false;
    }
  }

  function cancel() {
    editing = false;
    problem = undefined;
    token = '';
  }
</script>

<ListRow class="wraps">
  {title}
  {#snippet description()}{@render words()}{/snippet}
  {#snippet end()}
    {#if !open}
      <Button size="sm" onclick={() => (editing = true)}>Replace</Button>
      <Button size="sm" variant="ghost" onclick={() => (asking = true)}>Remove</Button>
    {/if}
  {/snippet}
</ListRow>
{#if open}
  <li>
    <form onsubmit={submit}>
      <TextField
        label="Token"
        type="password"
        mono
        autocomplete="off"
        spellcheck={false}
        placeholder="github_pat_…"
        error={problem}
        disabled={saving}
        bind:value={token}
      />
      <Button variant="primary" type="submit" loading={saving} disabled={!token.trim()}>Save</Button>
      {#if saved}<Button variant="ghost" onclick={cancel}>Cancel</Button>{/if}
    </form>
  </li>
{/if}

<ConfirmDialog
  bind:open={asking}
  title={removing.title}
  description={removing.description}
  confirm="Remove"
  onconfirm={() => remove().catch((e: unknown) => otto.complain(e))}
/>

<style>
  form {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mica-space-2);
    padding: var(--mica-space-2) var(--mica-space-4);
  }

  form > :global(:first-child) {
    flex: 1 1 16rem;
  }
</style>

<script lang="ts">
  // A private app's GitHub token: paste it once, then replace or remove it.
  // otto never sends it back, so this only knows if there is one.
  import { Button, ConfirmDialog, ListRow, TextField } from 'mica';
  import { api } from '../lib/api';
  import type { Otto } from '../lib/otto.svelte';
  import { newTokenUrl } from '../lib/token';
  import type { AppView } from '../lib/types';

  let { otto, app }: { otto: Otto; app: AppView } = $props();

  let editing = $state(false);
  let token = $state('');
  let problem = $state<string | undefined>();
  let saving = $state(false);
  let removing = $state(false);
  const open = $derived(editing || !app.token_saved);

  async function save(e: SubmitEvent) {
    e.preventDefault();
    saving = true;
    problem = undefined;
    try {
      otto.put(await api.save_token(app.name, token));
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

  async function remove() {
    try {
      otto.put(await api.remove_token(app.name));
    } catch (e) {
      otto.complain(e);
    }
  }
</script>

<ListRow class="wraps">
  Token for {app.shown_name}
  {#snippet description()}
    {#if app.token_saved}
      Saved. otto uses it for {app.shown_name} and no other app, and never shows it again.
      {#if app.check_error}<span role="alert">{app.check_error}</span>{/if}
    {:else}
      {app.shown_name}'s repository is private.
      <a href={newTokenUrl(app)} target="_blank" rel="noreferrer">Make a token on GitHub</a>: under Repository access pick
      only {app.repo}, and leave Contents on Read-only.
    {/if}
  {/snippet}
  {#snippet end()}
    {#if !open}
      <Button size="sm" onclick={() => (editing = true)}>Replace</Button>
      <Button size="sm" variant="ghost" onclick={() => (removing = true)}>Remove</Button>
    {/if}
  {/snippet}
</ListRow>
{#if open}
  <li>
    <form onsubmit={save}>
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
      {#if app.token_saved}<Button variant="ghost" onclick={cancel}>Cancel</Button>{/if}
    </form>
  </li>
{/if}

<ConfirmDialog
  bind:open={removing}
  title="Remove {app.shown_name}'s token?"
  description="otto can't deploy {app.shown_name} until you add another. Other apps aren't affected. The token itself keeps working until you delete it on GitHub."
  confirm="Remove"
  onconfirm={remove}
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

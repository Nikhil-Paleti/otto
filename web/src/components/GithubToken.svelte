<script lang="ts">
  // The GitHub token for the private apps: paste it once, then replace or
  // remove it. otto never sends it back, so this only knows if there is one.
  import { Button, Card, ConfirmDialog, TextField } from 'mica';
  import { api } from '../lib/api';
  import { newTokenUrl } from '../lib/token';
  import type { TokenStatus } from '../lib/types';

  interface Props {
    status: TokenStatus;
    onchange: (status: TokenStatus) => void;
  }

  let { status, onchange }: Props = $props();

  let editing = $state(false);
  let token = $state('');
  let problem = $state<string | undefined>();
  let saving = $state(false);
  let removeOpen = $state(false);

  const names = $derived(status.apps.map((a) => a.name).join(', '));
  const repos = $derived(status.apps.map((a) => a.repo).join(', '));

  async function save(e: SubmitEvent) {
    e.preventDefault();
    saving = true;
    problem = undefined;
    try {
      onchange(await api.save_token(token));
      editing = false;
    } catch (e) {
      problem = e instanceof Error ? e.message : String(e);
    } finally {
      token = '';
      saving = false;
    }
  }

  async function remove() {
    problem = undefined;
    try {
      onchange(await api.remove_token());
    } catch (e) {
      problem = e instanceof Error ? e.message : String(e);
    }
  }
</script>

<Card label="GitHub token">
  <h2>GitHub token</h2>
  {#if status.set && !editing}
    <p>otto has a token to read {names}. It's kept on the server and never shown again.</p>
    {#if problem}<p>{problem}</p>{/if}
    <div class="actions">
      <Button onclick={() => (editing = true)}>Replace</Button>
      <Button variant="ghost" onclick={() => (removeOpen = true)}>Remove</Button>
    </div>
  {:else}
    <p>
      {names} is in a private repository, so otto needs a token to read it.
      <a href={newTokenUrl(status.apps)} target="_blank" rel="noreferrer">Make one on GitHub</a>:
      under Repository access pick only {repos}, and leave Contents on Read-only.
    </p>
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
      <div class="actions">
        <Button variant="primary" type="submit" loading={saving} disabled={!token.trim()}>Save</Button>
        {#if status.set}
          <Button
            variant="ghost"
            onclick={() => {
              editing = false;
              problem = undefined;
              token = '';
            }}>Cancel</Button
          >
        {/if}
      </div>
    </form>
  {/if}
</Card>

<ConfirmDialog
  bind:open={removeOpen}
  title="Remove the GitHub token?"
  description={`otto can't deploy ${names} until you add another. The token itself keeps working until you delete it on GitHub.`}
  confirm="Remove"
  onconfirm={remove}
/>

<style>
  h2 {
    font: var(--mica-type-title-large);
    letter-spacing: var(--mica-tracking-title-large);
  }
  p {
    color: var(--mica-on-surface-variant);
    overflow-wrap: anywhere;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: var(--mica-space-3);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--mica-space-2);
  }
</style>

<script lang="ts">
  // A private app's GitHub token: paste it once, then replace or remove it.
  // otto never sends it back, so this only knows if there is one.
  import { Button, Card, ConfirmDialog, TextField } from 'mica';
  import { api } from '../lib/api';
  import { newTokenUrl } from '../lib/token';
  import type { AppView } from '../lib/types';

  interface Props {
    app: AppView;
    onchange: () => void;
  }

  let { app, onchange }: Props = $props();

  let editing = $state(false);
  let token = $state('');
  let problem = $state<string | undefined>();
  let saving = $state(false);
  let removeOpen = $state(false);

  async function save(e: SubmitEvent) {
    e.preventDefault();
    saving = true;
    problem = undefined;
    try {
      await api.save_token(app.name, token);
      onchange();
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
      await api.remove_token(app.name);
      onchange();
    } catch (e) {
      problem = e instanceof Error ? e.message : String(e);
    }
  }
</script>

<Card label={`GitHub token for ${app.name}`}>
  <h2>GitHub token for {app.name}</h2>
  {#if app.token_saved && !editing}
    <p>otto has a token to read {app.name} and nothing else. It's kept on the server and never shown again.</p>
    {#if problem}<p>{problem}</p>{/if}
    <div class="actions">
      <Button onclick={() => (editing = true)}>Replace</Button>
      <Button variant="ghost" onclick={() => (removeOpen = true)}>Remove</Button>
    </div>
  {:else}
    <p>
      {app.name} is in a private repository, so otto needs a token to read it.
      <a href={newTokenUrl(app)} target="_blank" rel="noreferrer">Make one on GitHub</a>:
      under Repository access pick only {app.repo}, and leave Contents on Read-only.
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
        {#if app.token_saved}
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
  title={`Remove ${app.name}'s token?`}
  description={`otto can't deploy ${app.name} until you add another. The token itself keeps working until you delete it on GitHub.`}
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

<script lang="ts">
  // Adding a website or an app: which repository it comes from and where it
  // answers. The server checks each one and says what's wrong.
  import { Button, Dialog, SegmentedControl, Switch, TextField } from 'mica';
  import { api } from '../lib/api';
  import type { Otto } from '../lib/otto.svelte';
  import type { Adding, NewApp } from '../lib/types';

  let { otto }: { otto: Otto } = $props();

  const KINDS = [
    { value: 'site', label: 'Website' },
    { value: 'app', label: 'App' },
  ] as const;
  const empty = (): NewApp => ({ kind: 'site', name: '', repository: '', at: '', private: false });

  let app = $state(empty());
  let server = $state.raw<Adding | null>(null);
  let problem = $state<string | undefined>();
  let saving = $state(false);
  const site = $derived(app.kind === 'site');

  $effect(() => {
    if (otto.adding) void ask();
  });

  async function ask() {
    server = null;
    try {
      server = await api.adding();
    } catch (e) {
      server = { owner: null, problem: otto.said(e) };
    }
  }

  async function add() {
    saving = true;
    problem = undefined;
    try {
      const { name } = await api.add(app);
      await otto.load();
      otto.adding = false;
      otto.router.go({ page: 'app', app: name });
    } catch (e) {
      problem = otto.said(e);
    } finally {
      saving = false;
    }
  }

  function clear() {
    app = empty();
    problem = undefined;
  }
</script>

<Dialog bind:open={otto.adding} title="Add a website or an app" onclose={clear} onsubmit={add}>
  {#if server?.problem}
    <p role="alert">{server.problem}</p>
  {:else}
    <div class="fields">
      <SegmentedControl label="What to add" options={[...KINDS]} fill bind:value={app.kind} />
      <TextField
        label="Repository"
        description={server ? `On your GitHub, ${server.owner}.` : undefined}
        placeholder="blog"
        autocomplete="off"
        spellcheck={false}
        required
        bind:value={app.repository}
      />
      <Switch bind:checked={app.private} description="otto asks you for a GitHub token next.">Private repository</Switch>
      <TextField
        label="Name"
        description={site
          ? 'A short name for its folder and its releases, in a-z, 0-9 and -.'
          : 'Also the name of its program, its service and its folder on the server.'}
        placeholder={site ? 'blog' : 'notes'}
        autocomplete="off"
        autocapitalize="none"
        spellcheck={false}
        required
        bind:value={app.name}
      />
      {#if site}
        <TextField
          label="Address"
          description="Point it at the server in your DNS settings yourself. otto does the rest when you first deploy."
          placeholder="blog.example.com"
          inputmode="url"
          autocomplete="off"
          autocapitalize="none"
          spellcheck={false}
          required
          bind:value={app.at}
        />
      {:else}
        <TextField
          label="Port"
          description="Where it answers /healthz on the server. Its first install there is yours to do by hand."
          placeholder="8004"
          inputmode="numeric"
          autocomplete="off"
          required
          bind:value={app.at}
        />
      {/if}
      {#if problem}<p role="alert">{problem}</p>{/if}
    </div>
  {/if}
  {#snippet footer()}
    <Button variant="ghost" onclick={() => (otto.adding = false)}>{server?.problem ? 'Close' : 'Cancel'}</Button>
    {#if !server?.problem}<Button variant="primary" type="submit" loading={saving} disabled={!server}>Add</Button>{/if}
  {/snippet}
</Dialog>

<style>
  .fields {
    display: flex;
    flex-direction: column;
    gap: var(--mica-space-4);
  }

  p {
    margin: 0;
    color: var(--mica-error);
    overflow-wrap: anywhere;
  }
</style>

<script lang="ts">
  // A private app's GitHub token, which otto reads its repository with.
  import { api } from '../lib/api';
  import type { Otto } from '../lib/otto.svelte';
  import { newTokenUrl } from '../lib/token';
  import type { AppView } from '../lib/types';
  import TokenRow from './TokenRow.svelte';

  let { otto, app }: { otto: Otto; app: AppView } = $props();
</script>

<TokenRow
  {otto}
  title="Token for {app.shown_name}"
  saved={app.token_saved}
  save={async (token) => otto.put(await api.save_token(app.name, token))}
  remove={async () => otto.put(await api.remove_token(app.name))}
  removing={{
    title: `Remove ${app.shown_name}'s token?`,
    description: `otto can't deploy ${app.shown_name} until you add another. Other apps aren't affected. The token itself keeps working until you delete it on GitHub.`,
  }}
>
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
</TokenRow>

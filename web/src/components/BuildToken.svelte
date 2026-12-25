<script lang="ts">
  // The one GitHub token that starts builds, for every app built on GitHub.
  import { api } from '../lib/api';
  import type { Otto } from '../lib/otto.svelte';
  import { newBuildTokenUrl } from '../lib/token';
  import TokenRow from './TokenRow.svelte';

  let { otto }: { otto: Otto } = $props();
  const apps = $derived((otto.apps ?? []).filter((a) => a.github_build));
  const names = $derived(apps.map((a) => a.repo.split('/')[1]).join(', '));
</script>

{#if otto.buildToken !== null}
  <TokenRow
    {otto}
    title="Build token"
    saved={otto.buildToken}
    save={async (token) => otto.keepBuildToken(await api.save_build_token(token))}
    remove={async () => otto.keepBuildToken(await api.remove_build_token())}
    removing={{
      title: 'Remove the build token?',
      description:
        "otto can't start builds on GitHub until you add another. It still deploys the releases that are there. The token itself keeps working until you delete it on GitHub.",
    }}
  >
    {#snippet description()}
      {#if otto.buildToken}
        Saved. otto starts builds on GitHub with it when you press Build and deploy, and never shows it again.
      {:else}
        Build and deploy needs it to start builds on GitHub.
        <a href={newBuildTokenUrl(apps[0]?.repo)} target="_blank" rel="noreferrer">Make a token on GitHub</a>: under
        Repository access pick {names || 'the apps to build'}, and leave Actions on Read and write.
      {/if}
    {/snippet}
  </TokenRow>
{/if}

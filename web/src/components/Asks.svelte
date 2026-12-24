<script lang="ts">
  // The question before a deploy starts: what it does, and a yes or no.
  import { ConfirmDialog } from 'mica';
  import type { Asked, Otto } from '../lib/otto.svelte';
  import { isBefore, shortTag, whatBuildingDoes, whatHappens } from '../lib/status';

  let { otto }: { otto: Otto } = $props();

  // Kept while the dialog closes, so its words don't change on the way out.
  let asked = $state.raw<Asked | null>(null);
  $effect.pre(() => {
    if (otto.asked) asked = otto.asked;
  });
  const back = $derived(!!asked?.release && isBefore(asked.app, asked.release));
</script>

{#if asked}
  {@const { app, release } = asked}
  <ConfirmDialog
    bind:open={() => otto.asked !== null, (open) => open || (otto.asked = null)}
    title={!release
      ? `Build ${app.shown_name} on the server and deploy it?`
      : back
        ? `Roll ${app.shown_name} back to ${shortTag(release.tag)}?`
        : `Deploy ${shortTag(release.tag)} to ${app.shown_name}?`}
    description={release ? whatHappens(app, release) : whatBuildingDoes(app)}
    confirm={!release ? 'Build and deploy' : back ? 'Roll back' : 'Deploy'}
    tone="primary"
    onconfirm={() => otto.deploy({ app, release })}
  />
{/if}

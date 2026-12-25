<script lang="ts">
  // One app on Overview: where it stands, and the one thing to do about it.
  import { AppMark, Button, Icon, ListRow } from 'mica';
  import type { Otto } from '../lib/otto.svelte';
  import { needsBuild, shortTag, standing, STATUS, wentWrong } from '../lib/status';
  import type { AppView } from '../lib/types';
  import { momentText } from '../lib/when';

  let { otto, app }: { otto: Otto; app: AppView } = $props();
  const { group } = $derived(standing(app));
  const build = $derived(needsBuild(app));
  const last = $derived(app.last_deploy);
  const wrong = $derived(wentWrong(app));
  const noToken = $derived(app.private && !app.token_saved);
</script>

<ListRow class="wraps" href={group === 'now' && last ? `/deploys/${last.id}` : `/apps/${app.name}`}>
  {#snippet leading()}<AppMark name={app.shown_name} decorative />{/snippet}
  {app.shown_name}
  {#snippet description()}
    {#if last?.status === 'building'}
      GitHub is building <span class="mono">{shortTag(last.release)}</span>
    {:else if group === 'now' && last}
      <span class="mono">{shortTag(last.release)}</span> is going in
    {:else if noToken}
      otto can't read it without a token of its own
    {:else if wrong?.status === 'rolled_back' && app.current}
      <span class="mono">{shortTag(wrong.release)}</span> didn't start, so <span class="mono">{shortTag(app.current)}</span> is back
    {:else if wrong}
      <span class="mono">{shortTag(wrong.release)}</span>: {STATUS[wrong.status].label.toLowerCase()}
    {:else if app.check_error}
      {app.check_error}
    {:else if build && app.main}
      New on main: <span class="mono">{shortTag(app.main.tag)}</span>
      {app.main.title}
    {:else if build}
      No release yet, and the server can build it
    {:else if group === 'ready' && app.latest}
      <span class="mono">{shortTag(app.latest.tag)}</span>
      {#if app.latest.title !== app.latest.tag}{app.latest.title}{/if}
    {:else if app.current}
      <span class="mono">{shortTag(app.current)}</span>
      {#if last?.status === 'ok' && last.release === app.current}since {momentText(last.finished_at ?? last.started_at, otto.now)}{/if}
    {:else}
      No release on GitHub yet
    {/if}
  {/snippet}
  {#snippet end()}
    {#if noToken}
      <Button size="sm" href="/settings/github">Add token</Button>
    {:else if wrong}
      <Button size="sm" href="/deploys/{wrong.id}">See why</Button>
    {:else if build}
      <Button size="sm" disabled={otto.blocked(app)} onclick={() => otto.ask(app, null)}>Build</Button>
    {:else if group === 'ready' && app.latest}
      <Button size="sm" disabled={otto.blocked(app)} onclick={() => otto.ask(app, app.latest)}>Deploy</Button>
    {:else}
      <Icon name="chevron-right" />
    {/if}
  {/snippet}
</ListRow>

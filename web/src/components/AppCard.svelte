<script lang="ts">
  // One app: what runs on the server, the newest build, and the buttons
  // that change it.
  import { Badge, Button, Card, Icon, RelativeTime, StatusDot } from 'mica';
  import { canDeployLatest, rollbackTarget, shortTag, standing, STATUS } from '../lib/status';
  import type { AppView, Release } from '../lib/types';

  interface Props {
    app: AppView;
    /** Another deploy is running, so nothing can start. */
    busy: boolean;
    refreshing: boolean;
    ondeploy: (app: AppView, release: Release, kind: 'deploy' | 'rollback') => void;
    onbuild: (app: AppView) => void;
    onrefresh: (app: AppView) => void;
    onopen: (id: number) => void;
  }

  let { app, busy, refreshing, ondeploy, onbuild, onrefresh, onopen }: Props = $props();

  const stand = $derived(standing(app));
  const back = $derived(rollbackTarget(app));
  const last = $derived(app.last_deploy);
</script>

<Card label={app.name}>
  <div class="head">
    <h2>{app.name}</h2>
    <Badge color={stand.color}>{stand.label}</Badge>
  </div>

  <dl>
    <dt>Running</dt>
    <dd class:mono={!!app.current}>{app.current ? shortTag(app.current) : 'Not known yet'}</dd>
    <dt>Newest build</dt>
    <dd>
      {#if app.latest}
        <span class="mono">{shortTag(app.latest.tag)}</span>
        {#if app.latest.title !== app.latest.tag}<span class="title">{app.latest.title}</span>{/if}
        {#if app.latest.published_at}<span class="when"><RelativeTime value={app.latest.published_at} /></span>{/if}
      {:else}
        None on GitHub yet
      {/if}
    </dd>
    {#if last}
      <dt>Last deploy</dt>
      <dd>
        <StatusDot state={STATUS[last.status].dot} label={STATUS[last.status].label} live={last.status === 'running'} />
        <span class="mono">{shortTag(last.release)}</span>
        <span class="when"><RelativeTime value={last.started_at} /></span>
      </dd>
    {/if}
  </dl>

  {#if app.check_error}
    <p class="problem">{app.check_error}</p>
  {/if}

  <div class="actions">
    {#if app.latest && canDeployLatest(app)}
      <Button variant="primary" disabled={busy} onclick={() => ondeploy(app, app.latest!, 'deploy')}>
        Deploy {shortTag(app.latest.tag)}
      </Button>
    {/if}
    {#if app.can_build}
      <Button disabled={busy} onclick={() => onbuild(app)}>Build and deploy</Button>
    {/if}
    {#if back}
      <Button disabled={busy} onclick={() => ondeploy(app, back, 'rollback')}>
        Roll back to {shortTag(back.tag)}
      </Button>
    {/if}
    <Button variant="ghost" loading={refreshing} onclick={() => onrefresh(app)}>
      {#snippet icon()}<Icon name="refresh" />{/snippet}
      Check GitHub
    </Button>
    {#if last}
      <Button variant="ghost" onclick={() => onopen(last.id)}>View log</Button>
    {/if}
  </div>
</Card>

<style>
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--mica-space-1) var(--mica-space-3);
  }
  h2 {
    font: var(--mica-type-title-large);
    letter-spacing: var(--mica-tracking-title-large);
  }
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--mica-space-2) var(--mica-space-4);
  }
  dt {
    color: var(--mica-on-surface-variant);
  }
  dd {
    margin: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mica-space-2);
    min-width: 0;
  }
  .mono {
    font-family: var(--mica-font-mono);
    letter-spacing: 0;
  }
  .title {
    color: var(--mica-on-surface-variant);
    overflow-wrap: anywhere;
  }
  .when {
    color: var(--mica-on-surface-variant);
  }
  .problem {
    color: var(--mica-on-surface-variant);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--mica-space-2);
  }
</style>

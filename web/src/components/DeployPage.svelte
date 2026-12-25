<script lang="ts">
  // One deploy: how it went, and its log, live while it runs.
  import { Badge, Button, EmptyState, Icon, PageHeader, Panel, SkeletonRows } from 'mica';
  import { api, ApiError } from '../lib/api';
  import type { Otto } from '../lib/otto.svelte';
  import { shortTag, STATUS, underWay, whatWentWrong } from '../lib/status';
  import type { Deploy, Line, Release } from '../lib/types';
  import { momentText, tookText } from '../lib/when';
  import DeployLog from './DeployLog.svelte';

  let { otto, id }: { otto: Otto; id: number } = $props();

  let deploy = $state.raw<Deploy | null>(null);
  let lines = $state.raw<Line[]>([]);
  let problem = $state<string | null>(null);
  let missing = $state(false);

  $effect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let sawRunning = false;
    let after = 0;

    async function poll() {
      try {
        const got = await api.deploy_log(id, after);
        if (stopped) return;
        problem = null;
        deploy = got.deploy;
        after = got.lines.at(-1)?.seq ?? after;
        if (got.lines.length) lines = [...lines, ...got.lines];
        if (underWay(got.deploy)) sawRunning = true;
        else {
          if (sawRunning) otto.finished(got.deploy);
          return;
        }
      } catch (e) {
        if (stopped) return;
        if (e instanceof ApiError && e.status === 404) {
          missing = true;
          return;
        }
        // otto installing itself restarts, and answers nothing for a moment.
        problem =
          deploy?.app === 'otto' && deploy.status === 'running'
            ? 'otto is restarting. The log carries on when it’s back.'
            : otto.said(e);
      }
      timer = setTimeout(poll, 1000);
    }
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  });

  const app = $derived(deploy ? otto.app(deploy.app) : undefined);
  const wrong = $derived(deploy && whatWentWrong(deploy, otto.shown(deploy.app)));
  const note = $derived.by(() => {
    if (problem) return problem;
    if (deploy?.status === 'building') return 'GitHub is building it…';
    if (deploy?.status === 'running') return lines.length ? 'Working…' : 'Waiting for the first line…';
    return lines.length ? undefined : 'It printed nothing.';
  });
  const listed = (tag: string | null): Release | undefined => app?.releases.find((r) => r.tag === tag);
  /** What the button at the top puts live: this one again, or the one before it. */
  const again = $derived(wrong && deploy && app?.current !== deploy.release ? listed(deploy.release) : undefined);
  const before = $derived(deploy?.status === 'ok' && app?.current === deploy.release ? listed(deploy.previous) : undefined);
</script>

<main class="otto-page" aria-label="Deploy">
  <PageHeader
    title={deploy ? `${otto.shown(deploy.app)} ${deploy.kind === 'rollback' ? 'back to ' : ''}${shortTag(deploy.release)}` : 'Deploy'}
    sticky
    back={() => otto.router.leave({ page: 'deploys' })}
  >
    {#snippet actions()}
      {#if app && again}
        <Button disabled={otto.blocked(app)} onclick={() => otto.ask(app, again)}>Try again</Button>
      {:else if app && wrong && (app.can_build ? deploy?.kind === 'build' : deploy?.status === 'build_failed' && app.github_build === 'ready')}
        <Button disabled={otto.blocked(app)} onclick={() => otto.ask(app, null)}>Try again</Button>
      {:else if app && before}
        <Button disabled={otto.blocked(app)} onclick={() => otto.ask(app, before)}>Roll back</Button>
      {/if}
    {/snippet}
  </PageHeader>

  <div class="otto-body deploy">
    {#if missing}
      <EmptyState title="otto has no deploy {id}">
        {#snippet action()}<Button href="/deploys">All deploys</Button>{/snippet}
      </EmptyState>
    {:else if !deploy}
      {#if problem}<p>{problem}</p>{:else}<SkeletonRows count={6} label="Loading the deploy" />{/if}
    {:else}
      {@const status = STATUS[deploy.status]}
      <div class="facts">
        <Badge color={status.badge}>{status.label}</Badge>
        {#if deploy.previous}
          <span><span class="mono">{shortTag(deploy.previous)}</span> to <span class="mono">{shortTag(deploy.release)}</span></span>
        {:else}
          <span class="mono">{shortTag(deploy.release)}</span>
        {/if}
        {#if deploy.kind === 'build'}<span>Built on the server</span>{/if}
        {#if deploy.build_url}
          <Button size="sm" href={deploy.build_url} target="_blank" rel="noreferrer">
            {#snippet icon()}<Icon name="external" />{/snippet}
            Build on GitHub
          </Button>
        {/if}
        <span>
          {momentText(deploy.started_at, otto.now)}{#if deploy.finished_at}, took {tookText(deploy.started_at, deploy.finished_at)}{/if}, by
          {deploy.by_user}
        </span>
      </div>
      {#if wrong}
        <Panel title={wrong.title} color={status.badge}><p>{wrong.text}</p></Panel>
      {/if}
      <DeployLog {lines} {note} running={underWay(deploy)} />
    {/if}
  </div>
</main>

<style>
  /* Fits the page, so that a long log scrolls in its own box and all above it
     stays in view. */
  .deploy {
    flex: 1;
    min-height: 0;
  }

  .deploy > :global(:not([role='log'])) {
    flex-shrink: 0;
  }

  /* Where little height is left, such as on a phone on its side, the log
     keeps some and the page scrolls too. */
  @media (height < 32rem) {
    .deploy > :global([role='log']) {
      min-height: 12rem;
    }
  }

  .facts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mica-space-2) var(--mica-space-4);
    color: var(--mica-on-surface-variant);
  }

  p {
    margin: 0;
    max-width: 65ch;
    color: var(--mica-on-surface-variant);
  }
</style>

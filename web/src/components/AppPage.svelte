<script lang="ts">
  // One app: what runs, the newest build, and under them every build it can
  // go to or every deploy it had.
  import { AppMark, Badge, Button, EmptyState, Icon, ListRow, PageHeader, RelativeTime, SegmentedControl } from 'mica';
  import { DeployList } from '../lib/deploy-list.svelte';
  import type { Otto } from '../lib/otto.svelte';
  import { canDeployLatest, isBefore, shortTag, standing, whatsLeft } from '../lib/status';
  import type { AppView } from '../lib/types';
  import History from './History.svelte';

  let { otto, app }: { otto: Otto; app: AppView } = $props();
  const { label, color } = $derived(standing(app));
  const last = $derived(app.last_deploy);
  const noToken = $derived(app.private && !app.token_saved);
  const newest = $derived(canDeployLatest(app) ? app.latest : null);

  const TABS = [
    { value: 'builds', label: 'Builds' },
    { value: 'deploys', label: 'Deploys' },
  ] as const;
  let tab = $state<'builds' | 'deploys'>('builds');

  // svelte-ignore state_referenced_locally
  const history = new DeployList(otto, app.name);
  $effect(() => {
    void otto.deploys;
    if (tab === 'deploys') void history.load();
  });
</script>

<main class="otto-page" aria-label={app.shown_name}>
  <PageHeader title={app.shown_name} breadcrumb={[{ label: 'Overview', href: '/' }]} sticky>
    {#snippet icon()}<AppMark name={app.shown_name} size={24} decorative />{/snippet}
    {#snippet actions()}
      {#if app.github_build === 'needs_token' && !noToken}
        <Button href="/settings/github">Add build token</Button>
      {:else if (app.can_build || app.github_build) && !noToken}
        <Button variant={newest ? 'secondary' : 'primary'} disabled={otto.blocked(app)} onclick={() => otto.ask(app, null)}>Build and deploy</Button>
      {/if}
      {#if noToken}
        <Button variant="primary" href="/settings/github">Add token</Button>
      {:else if newest}
        <Button variant="primary" disabled={otto.blocked(app)} onclick={() => otto.ask(app, newest)}>Deploy newest</Button>
      {/if}
    {/snippet}
  </PageHeader>
  <div class="otto-body">
    <ul>
      <ListRow class="wraps">
        Running
        {#snippet description()}
          {#if app.current}
            <span class="mono">{shortTag(app.current)}</span>
            {#if last?.status === 'ok' && last.release === app.current}<RelativeTime value={last.finished_at ?? last.started_at} />{/if}
            {#if app.main?.running === 'unknown'}It isn't one of the newest 100 commits on main.{/if}
          {:else}
            {whatsLeft(app)}
          {/if}
        {/snippet}
        {#snippet end()}<Badge {color}>{label}</Badge>{/snippet}
      </ListRow>
      <ListRow class="wraps">
        {app.can_build ? 'Newest on main' : 'Newest build'}
        {#snippet description()}
          {#if app.main && !noToken}
            <span class="mono">{shortTag(app.main.tag)}</span>
            {app.main.title}
            {#if app.main.committed_at}<RelativeTime value={app.main.committed_at} />{/if}
          {:else if app.can_build}
            {noToken ? "otto can't see it without a token" : "otto hasn't read it yet"}
          {:else if app.latest}
            <span class="mono">{shortTag(app.latest.tag)}</span>
            {#if app.latest.published_at}<RelativeTime value={app.latest.published_at} />{/if}
          {:else}
            {noToken ? "otto can't see it without a token" : 'No release on GitHub yet'}
          {/if}
        {/snippet}
        {#snippet end()}
          <Button variant="ghost" label="Open the repository" href="https://github.com/{app.repo}" target="_blank" rel="noreferrer">
            {#snippet icon()}<Icon name="external" />{/snippet}
          </Button>
        {/snippet}
      </ListRow>
      {#if app.check_error && !noToken}
        <ListRow class="wraps">
          Last check
          {#snippet description()}{app.check_error}{/snippet}
          {#snippet end()}{#if app.private}<Button size="sm" href="/settings/github">Token</Button>{/if}{/snippet}
        </ListRow>
      {/if}
    </ul>

    <div><SegmentedControl label="Show" options={[...TABS]} bind:value={tab} /></div>

    {#if tab === 'builds'}
      {#if app.releases.length}
        <ul>
          {#each app.releases as release (release.tag)}
            <ListRow class="wraps">
              {release.title}
              {#snippet description()}
                <span class="mono">{shortTag(release.tag)}</span>
                {#if release.published_at}<RelativeTime value={release.published_at} />{/if}
              {/snippet}
              {#snippet end()}
                {#if release.tag === app.current}
                  <Badge color="ok">Running</Badge>
                {:else}
                  <Button variant="ghost" size="sm" disabled={otto.blocked(app)} onclick={() => otto.ask(app, release)}>
                    {isBefore(app, release) ? 'Roll back' : 'Deploy'}
                  </Button>
                {/if}
              {/snippet}
            </ListRow>
          {/each}
        </ul>
      {:else if app.can_build && !noToken}
        <EmptyState title="Your server builds this site" description="Build and deploy takes the newest commit on main. The ones before it are under Deploys." />
      {:else}
        <EmptyState
          title="No builds yet"
          description={noToken ? 'Add a GitHub token and its builds show up here.' : 'Each release on GitHub shows up here.'}
        />
      {/if}
    {:else}
      <History {otto} {history} />
    {/if}
  </div>
</main>

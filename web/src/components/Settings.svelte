<script lang="ts">
  // Settings, laid out as slate's are: on a computer the section names are
  // on the left and one section shows beside them; where there's no room for
  // both, like on a phone, it's one long page.
  import { AccentPicker, AppMark, Button, Icon, ListRow, NavItem, NavSection, PageHeader, Subhead, Switch, breakpoints, toast, type IconName } from 'mica';
  import type { Snippet } from 'svelte';
  import type { Otto } from '../lib/otto.svelte';
  import { SECTIONS, type SettingsSection } from '../lib/route';
  import { RANGES } from '../lib/settings';
  import { shortTag } from '../lib/status';
  import { isAccent } from '../lib/theme';
  import BuildToken from './BuildToken.svelte';
  import GithubToken from './GithubToken.svelte';
  import NumberSetting from './NumberSetting.svelte';

  let { otto, section: at, phone }: { otto: Otto; section: SettingsSection; phone: boolean } = $props();
  const set = $derived(otto.settings);
  const apps = $derived(otto.apps ?? []);
  const own = $derived(otto.app('otto'));

  const TITLES: Record<SettingsSection, { title: string; icon: IconName }> = {
    apps: { title: 'Apps', icon: 'layers' },
    github: { title: 'GitHub', icon: 'cloud' },
    deploys: { title: 'Deploys', icon: 'clock' },
    theme: { title: 'Theme', icon: 'sun' },
    agents: { title: 'Agents', icon: 'bot' },
    about: { title: 'About otto', icon: 'settings' },
  };
  let width = $state(0);
  /** Room for the section names beside a section; the width is 0 until it's measured. */
  const beside = $derived(!phone && (width === 0 || width >= breakpoints.sm));

  // A section starts at its top; on the long page, that's scrolled to.
  let body: HTMLElement | undefined = $state();
  $effect(() => {
    if (!body) return;
    if (beside) body.scrollTop = 0;
    else if (at !== 'apps') body.querySelector(`[data-section="${at}"]`)?.scrollIntoView({ block: 'start' });
  });

  const address = `${location.origin}/mcp`;
  async function copy() {
    try {
      await navigator.clipboard.writeText(address);
      toast('Address copied');
    } catch {
      toast("Couldn't copy it here", { tone: 'problem' });
    }
  }
</script>

{#snippet appsRows()}
  {#each apps as app (app.name)}
    <ListRow href="/apps/{app.name}">
      {#snippet leading()}<AppMark name={app.shown_name} decorative />{/snippet}
      {app.shown_name}
      {#snippet description()}{app.repo}{app.private ? ', private' : ''}{app.can_build ? ', can be built on the server' : ''}{/snippet}
    </ListRow>
  {/each}
  <ListRow>
    Add a website or an app
    {#snippet description()}From a repository on your own GitHub account.{/snippet}
    {#snippet end()}<Button size="sm" onclick={() => (otto.adding = true)}>Add</Button>{/snippet}
  </ListRow>
{/snippet}

{#snippet githubRows()}
  <BuildToken {otto} />
  {#each apps.filter((a) => a.private) as app (app.name)}<GithubToken {otto} {app} />{/each}
  {#if set}
    <NumberSetting
      title="Check for new builds every"
      description="How often otto asks GitHub on its own."
      unit="min"
      range={RANGES.check_minutes}
      value={set.check_minutes}
      onset={(n) => otto.set({ check_minutes: n })}
    />
    <NumberSetting
      title="Builds to list"
      description="For each app, newest first. You can roll back to any of them."
      unit="builds"
      range={RANGES.builds_listed}
      value={set.builds_listed}
      onset={(n) => otto.set({ builds_listed: n })}
    />
  {/if}
{/snippet}

{#snippet deploysRows()}
  {#if set}
    <ListRow>
      Ask before a deploy starts
      {#snippet description()}
        {set.ask_before_deploy ? 'Deploy and Roll back say what will happen first.' : 'Deploy and Roll back start as soon as you press them.'}
      {/snippet}
      {#snippet end()}
        <Switch aria-label="Ask before a deploy starts" bind:checked={() => set.ask_before_deploy, (on) => void otto.set({ ask_before_deploy: on })} />
      {/snippet}
    </ListRow>
    <NumberSetting
      title="Give up waiting after"
      description="The server ends an install by itself after 15 minutes, so otto always waits a little longer."
      unit="min"
      range={RANGES.deploy_wait_minutes}
      value={set.deploy_wait_minutes}
      onset={(n) => otto.set({ deploy_wait_minutes: n })}
    />
  {/if}
{/snippet}

{#snippet themeRows()}
  {#if set}
    <ListRow>
      Theme color
      {#snippet description()}One color for the whole app, on every device. Light or dark follows the device.{/snippet}
      {#snippet end()}
        <AccentPicker
          label="Theme color"
          hideLabel
          value={isAccent(set.theme_color) ? set.theme_color : 'blue'}
          onchange={(color) => void otto.set({ theme_color: color })}
        />
      {/snippet}
    </ListRow>
  {/if}
{/snippet}

{#snippet agentsRows()}
  <ListRow>
    Address for agents
    {#snippet description()}{address}{/snippet}
    {#snippet end()}
      <Button size="sm" onclick={copy}>
        {#snippet icon()}<Icon name="copy" />{/snippet}
        Copy
      </Button>
    {/snippet}
  </ListRow>
  <ListRow>
    What agents can do
    {#snippet description()}They can see what runs, the builds and every log. They can't add, deploy or roll back.{/snippet}
  </ListRow>
  {#if otto.config?.login_admin_url}
    {@const admin = otto.config.login_admin_url}
    <ListRow>
      AI apps that can sign in
      {#snippet description()}You choose them on tessera's admin page, which may open only over Tailscale.{/snippet}
      {#snippet end()}
        <Button size="sm" href={admin} target="_blank" rel="noreferrer">
          {#snippet icon()}<Icon name="external" />{/snippet}
          Open tessera
        </Button>
      {/snippet}
    </ListRow>
  {/if}
{/snippet}

{#snippet aboutRows()}
  {#if own}
    <ListRow>
      Version
      {#snippet description()}
        {#if own.current}<span class="mono">{shortTag(own.current)}</span>{:else}Not known yet. otto knows after its first deploy of itself.{/if}
      {/snippet}
      {#snippet end()}<Button size="sm" href="/apps/otto">Open otto</Button>{/snippet}
    </ListRow>
  {/if}
  {#if otto.user}
    <ListRow>
      Signed in
      {#snippet description()}As {otto.user}{/snippet}
      {#snippet end()}
        {#if otto.config?.sign_out_url}<Button size="sm" href={otto.config.sign_out_url}>Sign out</Button>{/if}
      {/snippet}
    </ListRow>
  {/if}
{/snippet}

{#snippet section(id: SettingsSection, rows: Snippet)}
  {#if !beside || at === id}
    <section aria-label={TITLES[id].title} data-section={id}>
      <Subhead title={TITLES[id].title} />
      <ul>{@render rows()}</ul>
    </section>
  {/if}
{/snippet}

<main class="settings" class:beside aria-label="Settings" bind:clientWidth={width}>
  <PageHeader title="Settings" sticky back={phone ? undefined : () => otto.router.leave({ page: 'overview' })} />
  <div class="panes">
    {#if beside}
      <NavSection label="Sections" class="names">
        {#each SECTIONS as id (id)}
          <NavItem label={TITLES[id].title} active={at === id} onclick={() => otto.router.swap({ page: 'settings', section: id })}>
            {#snippet icon(active)}<Icon name={TITLES[id].icon} size="xl" filled={active} />{/snippet}
          </NavItem>
        {/each}
      </NavSection>
    {/if}
    <div class="body" bind:this={body}>
      {@render section('apps', appsRows)}
      {@render section('github', githubRows)}
      {@render section('deploys', deploysRows)}
      {@render section('theme', themeRows)}
      {@render section('agents', agentsRows)}
      {@render section('about', aboutRows)}
    </div>
  </div>
</main>

<style>
  .settings {
    flex: 1;
    min-width: 0;
    position: relative;
    overflow-y: auto;
    padding-bottom: var(--page-end, 0);
  }

  /* The names stay put while a section scrolls beside them. */
  .beside {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .beside .panes {
    flex: 1;
    display: flex;
    min-height: 0;
  }

  .panes :global(.names) {
    flex: none;
    width: 240px;
    padding: var(--mica-space-3);
    overflow-y: auto;
  }

  .body {
    display: flex;
    flex-direction: column;
    gap: var(--mica-space-6);
    padding: var(--mica-space-4) 0 var(--mica-space-8);
  }

  .beside .body {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
  }

  section {
    max-width: 760px;
    /* Clear of the bar that stays over the top of the long page. */
    scroll-margin-top: calc(var(--mica-header-height) + var(--mica-space-6));
  }

  .body :global(.mica-subhead) {
    padding: 0 var(--mica-space-4) var(--mica-space-1);
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0 var(--mica-space-4);
  }

  /* A setting says what it does in full, and where that leaves its control
     no room, like on a phone, the control goes under the words. */
  .body :global(.mica-list-row) {
    flex-wrap: wrap;
    row-gap: 0;
    padding-block: var(--mica-space-2);
  }

  .body :global(.mica-list-row-main) {
    flex-basis: 13rem;
  }

  .body :global(.mica-list-row-description) {
    white-space: normal;
    overflow-wrap: anywhere;
  }

  .body :global(.mica-list-row-end) {
    margin-left: 0;
    /* No wider than the row, so the theme's colors go onto a second line on a phone. */
    max-width: 100%;
    padding-block: var(--mica-space-2);
  }

  .body :global(.number) {
    width: 7rem;
  }
</style>

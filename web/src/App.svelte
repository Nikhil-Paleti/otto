<script lang="ts">
  // The app window: sidebar on the left and the page beside it. Phones get
  // Phone instead.
  import { Button, EmptyState, Panel, SkeletonRows, Toaster, breakpoints } from 'mica';
  import { MediaQuery } from 'svelte/reactivity';
  import AddApp from './components/AddApp.svelte';
  import AppPage from './components/AppPage.svelte';
  import Asks from './components/Asks.svelte';
  import DeployPage from './components/DeployPage.svelte';
  import DeploysPage from './components/DeploysPage.svelte';
  import OverviewPage from './components/OverviewPage.svelte';
  import Phone from './components/Phone.svelte';
  import Settings from './components/Settings.svelte';
  import Sidebar from './components/Sidebar.svelte';
  import { Otto } from './lib/otto.svelte';
  import { Router } from './lib/router.svelte';
  import { isAccent, keepTheme, showTheme } from './lib/theme';

  const router = new Router();
  const otto = new Otto(router);
  void otto.start();

  /** Phone-sized screens (below mica's sm) get tabs instead of the sidebar. */
  const phone = new MediaQuery(`(width < ${breakpoints.sm}px)`);
  const route = $derived(router.route);
  const app = $derived(route.page === 'app' ? otto.app(route.app) : undefined);

  $effect(() => {
    const color = otto.settings?.theme_color;
    if (!isAccent(color)) return;
    showTheme(color);
    keepTheme(color);
  });

  // Every 30 seconds, and every 3 while something is under way.
  $effect(() => {
    const t = setInterval(() => void otto.load(), otto.busy ? 3000 : 30000);
    return () => clearInterval(t);
  });

  function onvisibilitychange() {
    if (document.visibilityState === 'visible') void otto.load();
  }
</script>

<svelte:window onpopstate={router.onpopstate} />
<svelte:document {onvisibilitychange} onclick={router.onclick} />

{#snippet page()}
  {#if otto.signedOut}
    <EmptyState class="alone" title="You're signed out">
      {#snippet action()}<Button onclick={() => location.reload()}>Sign in again</Button>{/snippet}
    </EmptyState>
  {:else if otto.apps === null && otto.problem}
    <EmptyState class="alone" title="otto isn't answering" description={otto.problem}>
      {#snippet action()}<Button onclick={() => otto.load()}>Try again</Button>{/snippet}
    </EmptyState>
  {:else if otto.apps === null}
    <div class="loading"><SkeletonRows count={6} leading="icon" description label="Loading apps" /></div>
  {:else if route.page === 'app'}
    {#if app}
      {#key app.name}<AppPage {otto} {app} />{/key}
    {:else}
      <EmptyState class="alone" title="otto doesn't deploy {route.app}">
        {#snippet action()}<Button href="/">Overview</Button>{/snippet}
      </EmptyState>
    {/if}
  {:else if route.page === 'deploys'}
    <DeploysPage {otto} app={route.app} phone={phone.current} />
  {:else if route.page === 'deploy'}
    {#key route.id}<DeployPage {otto} id={route.id} />{/key}
  {:else if route.page === 'settings'}
    <Settings {otto} section={route.section} phone={phone.current} />
  {:else}
    <OverviewPage {otto} />
  {/if}
{/snippet}

{#if phone.current}
  <Phone {otto}>{@render page()}</Phone>
{:else}
  <div class="shell mica-frame">
    <Sidebar {otto} />
    <Panel element="div" padded={false} label="Page" class="page">
      <div class="main" data-mica-page>{@render page()}</div>
    </Panel>
  </div>
{/if}

<Asks {otto} />
<AddApp {otto} />
<Toaster />

<style>
  /* otto fills the whole window, like a native app. mica's .mica-frame sets
     the sidebar on its ground and the page in as a rounded panel. */
  .shell {
    position: fixed;
    inset: 0;
    /* Clip can't scroll at all; hidden still does when something inside
       takes focus. */
    overflow: hidden;
    overflow: clip;
  }

  .shell :global(.page) {
    flex: 1;
  }

  .main {
    position: relative;
    height: 100%;
    min-width: 0;
    display: flex;
    /* Keep clear of the notch, status bar and home bar on iPad and iPhone. */
    padding: env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) 0;
  }

  .loading {
    flex: 1;
    padding: var(--mica-space-4);
  }

  :global(.alone) {
    flex: 1;
    align-self: center;
  }
</style>

<script lang="ts">
  // The deploys of one app or all of them, newest first, with a way to the
  // older ones.
  import { Button, EmptyState, ListGroup, SkeletonRows } from 'mica';
  import type { DeployList } from '../lib/deploy-list.svelte';
  import type { Otto } from '../lib/otto.svelte';
  import { byDay } from '../lib/when';
  import DeployRow from './DeployRow.svelte';

  interface Props {
    otto: Otto;
    history: DeployList;
    /** Under the day each one happened. */
    days?: boolean;
  }

  let { otto, history, days = false }: Props = $props();
  /** Says which app each one was, unless they're all one app's. */
  const named = $derived(!history.app);
</script>

{#if history.list === null}
  <SkeletonRows count={6} description label="Loading deploys" />
{:else if history.list.length}
  {#if days}
    {#each byDay(history.list, (d) => d.started_at, otto.now) as { day, list } (day)}
      <ListGroup title={day} collapsible={false}>
        {#each list as deploy (deploy.id)}<DeployRow {otto} {deploy} {named} />{/each}
      </ListGroup>
    {/each}
  {:else}
    <ul>
      {#each history.list as deploy (deploy.id)}<DeployRow {otto} {deploy} {named} day />{/each}
    </ul>
  {/if}
  {#if history.more}
    <div class="more"><Button variant="ghost" loading={history.loading} onclick={() => history.older()}>Show older deploys</Button></div>
  {/if}
{:else}
  <EmptyState title="No deploys yet" description="Each deploy and rollback shows up here with its log." />
{/if}

<style>
  .more {
    display: flex;
    justify-content: center;
  }
</style>

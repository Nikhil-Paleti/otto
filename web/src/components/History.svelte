<script lang="ts">
  // Every deploy and rollback, newest first.
  import { Badge, EmptyState, ListGroup, ListRow, RelativeTime } from 'mica';
  import { shortTag, STATUS } from '../lib/status';
  import type { Deploy } from '../lib/types';

  interface Props {
    deploys: Deploy[];
    selected: number | null;
    onopen: (id: number) => void;
  }

  let { deploys, selected, onopen }: Props = $props();
</script>

{#if deploys.length}
  <ListGroup title="History" count={deploys.length}>
    {#each deploys as d (d.id)}
      <ListRow current={d.id === selected} onclick={() => onopen(d.id)}>
        <span class="what">
          <strong>{d.app}</strong>
          {d.kind === 'rollback' ? 'rolled back to' : d.kind === 'build' ? 'built here, to' : 'to'}
          <span class="mono">{shortTag(d.release)}</span>
        </span>
        {#snippet description()}
          {d.by_user}, <RelativeTime value={d.started_at} />
        {/snippet}
        {#snippet end()}
          <Badge color={STATUS[d.status].badge}>{STATUS[d.status].short}</Badge>
        {/snippet}
      </ListRow>
    {/each}
  </ListGroup>
{:else}
  <EmptyState title="No deploys yet" description="Each deploy and rollback shows up here with its log." />
{/if}

<style>
  .mono {
    font-family: var(--mica-font-mono);
    letter-spacing: 0;
  }
  .what {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 0.35em;
  }
</style>

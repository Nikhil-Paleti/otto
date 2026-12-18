<script lang="ts">
  // One deploy's log, kept live while it runs.
  import { Badge, Panel, RelativeTime } from 'mica';
  import { api } from '../lib/api';
  import { shortTag, STATUS } from '../lib/status';
  import type { Deploy, Line } from '../lib/types';

  interface Props {
    id: number;
    onclose: () => void;
    /** Called once when a deploy this view watched comes to an end. */
    onfinished: (deploy: Deploy) => void;
  }

  let { id, onclose, onfinished }: Props = $props();

  let deploy = $state<Deploy | null>(null);
  let lines = $state<Line[]>([]);
  let problem = $state<string | null>(null);
  let box = $state<HTMLElement | null>(null);

  $effect(() => {
    const watching = id;
    let after = 0;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let sawRunning = false;
    deploy = null;
    lines = [];
    problem = null;

    async function poll() {
      try {
        const got = await api.deploy_log(watching, after);
        if (stopped) return;
        problem = null;
        deploy = got.deploy;
        if (got.lines.length) {
          lines = [...lines, ...got.lines];
          after = got.lines.at(-1)?.seq ?? after;
        }
        if (got.deploy.status === 'running') sawRunning = true;
        else {
          if (sawRunning) onfinished(got.deploy);
          return;
        }
      } catch (e) {
        if (stopped) return;
        // otto installing itself restarts, and answers nothing for a moment.
        problem =
          deploy?.app === 'otto' && deploy.status === 'running'
            ? 'otto is restarting to install itself; the log carries on when it’s back.'
            : e instanceof Error
              ? e.message
              : String(e);
      }
      timer = setTimeout(poll, 1000);
    }
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  });

  // Keep the newest line in view while it runs.
  $effect(() => {
    void lines.length;
    if (box && deploy?.status === 'running') box.scrollTop = box.scrollHeight;
  });
</script>

<Panel title={deploy ? `${deploy.app} ${deploy.kind === 'rollback' ? 'rollback' : 'deploy'}` : 'Deploy'} {onclose}>
  {#if deploy}
    <div class="meta">
      <Badge color={STATUS[deploy.status].badge}>{STATUS[deploy.status].label}</Badge>
      <span class="mono">{deploy.previous ? `${shortTag(deploy.previous)} → ` : ''}{shortTag(deploy.release)}</span>
      <span class="dim">by {deploy.by_user}, <RelativeTime value={deploy.started_at} /></span>
    </div>
  {/if}
  {#if problem}<p class="dim">{problem}</p>{/if}
  <div class="mica-prose">
    <pre bind:this={box}>{lines.length ? lines.map((l) => l.text).join('\n') : 'Waiting for the first line…'}</pre>
  </div>
</Panel>

<style>
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mica-space-2) var(--mica-space-3);
    margin-bottom: var(--mica-space-3);
  }
  .mono {
    font-family: var(--mica-font-mono);
  }
  .dim {
    color: var(--mica-text-3);
  }
  pre {
    max-height: 60vh;
    overflow: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>

<script lang="ts">
  // The bottom bar (2.5): what is shown and how much of it, the row-height slider, background work, uploads, Live.
  import { live } from '../lib/changes.svelte';
  import { pct as percent, rate } from '../lib/format';
  import { isAdmin } from '../lib/session.svelte';
  import { backgroundWork, status } from '../lib/status.svelte';
  import { summary } from '../lib/transfers.svelte';
  import { setRowHeight, ui } from '../lib/ui.svelte';
  import { ROW_MAX, ROW_MIN } from '../lib/layout';

  let { screen }: { screen: string } = $props();

  const work = $derived(isAdmin() ? backgroundWork(status.server) : null);
  const t = $derived(summary());
  const grid = $derived(screen === 'photos' || screen === 'folders');
  const gpu = $derived.by(() => {
    const g = status.server?.gpu || '';
    if (!g || /^off|not|none/i.test(g)) return '';
    return 'GPU ' + g.split(/[:(,]/)[0].trim();
  });
</script>

<footer class="bb">
  <span class="name ell">{ui.scope.name}</span>
  {#if ui.scope.count}<span class="num hide-s" style="white-space: nowrap">{ui.scope.count}</span>{/if}
  {#if grid}
    <span class="hair hide-s"></span>
    <input class="range hide-s" type="range" min={ROW_MIN} max={ROW_MAX} value={ui.rowHeight} oninput={(e) => setRowHeight(+(e.currentTarget as HTMLInputElement).value)} aria-label="Row height" title="Row height (Ctrl + wheel)" style="width: 96px" />
  {/if}
  <span class="grow"></span>
  {#if work}
    <a class="act hide-s" href="/overview"><span class="num">{work.label}{gpu ? ' · ' + gpu : ''}</span><span class="prog"><i style:width="{work.pct}%"></i></span></a>
  {/if}
  {#if t.running}
    <button class="act hide-s" type="button" onclick={() => (ui.drawer = !ui.drawer)}>
      <span class="num">Uploading {t.filesDone} of {t.files}{t.job ? ' to ' + t.job.where.split(' › ')[0] : ''}{t.rate ? ' · ' + rate(t.rate) : ''}</span>
      <span class="prog"><i style:width="{percent(t.bytesSent, t.bytesTotal)}%"></i></span>
    </button>
  {:else if t.interrupted || t.failed}
    <button class="act attn hide-s" type="button" onclick={() => (ui.drawer = true)}>
      {t.interrupted ? t.interrupted + (t.interrupted === 1 ? ' upload' : ' uploads') + ' to resume' : t.failed + (t.failed === 1 ? ' upload' : ' uploads') + ' failed'}
    </button>
  {/if}
  <span class="live" class:off={!live.connected} title={live.connected ? 'Changes appear as they happen' : 'Reconnecting to the server'}>{live.connected ? 'Live' : 'Reconnecting…'}</span>
</footer>

<script lang="ts">
  // The transfers drawer (1.9, lith's transfer-drawer.js): the queue and the history (30 days), a list of jobs on the
  // left and the chosen job's files on the right, in lith's words.
  import Icon from './Icon.svelte';
  import { bytes, pct, rate } from '../lib/format';
  import { navigate } from '../lib/router.svelte';
  import { cancel, clearHistory, counts, jobBytes, LIVE, markSeen, pause, remove, resume, summary, transfers, type Item, type Job } from '../lib/transfers.svelte';
  import { store, ui } from '../lib/ui.svelte';

  let tab = $state<'queue' | 'history'>(store.get('wirephoto.transfers.tab') === 'history' ? 'history' : 'queue');
  let selId = $state<string | null>(null);

  $effect(() => {
    markSeen();
  });

  const live = $derived(transfers.jobs.filter((j) => LIVE.includes(j.state)));
  const jobs = $derived(tab === 'queue' ? live : transfers.jobs.filter((j) => !LIVE.includes(j.state)));
  const sel = $derived(jobs.find((j) => j.id === selId) || jobs[0] || null);
  const s = $derived(summary());

  const STATE: Record<string, string> = { waiting: 'Waiting', running: 'Uploading', paused: 'Paused', interrupted: 'Interrupted by a reload', failed: 'Failed', done: 'Done', cancelled: 'Cancelled' };

  const when = (t: number) => {
    const d = new Date(t);
    const today = new Date().toDateString() === d.toDateString();
    return (today ? '' : d.toLocaleDateString(undefined, { day: 'numeric', month: 'short' }) + ' ') + d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
  };

  function sub(job: Job) {
    const c = counts(job);
    const b = jobBytes(job);
    const extra: string[] = [];
    if (c.skipped) extra.push(c.skipped + ' already there');
    if (c.copied) extra.push(c.copied + ' copied on the server');
    if (job.state === 'running') return [bytes(b.sent) + ' of ' + bytes(b.total), ...extra, rate(transfers.rate)].filter(Boolean).join(' · ');
    if (job.state === 'failed') return job.error || 'Failed';
    if (job.state === 'done') return [c.uploaded + ' uploaded', ...extra, when(job.finished || job.created)].join(' · ');
    return [STATE[job.state] || job.state, job.items.length + (job.items.length === 1 ? ' file' : ' files') + ', ' + bytes(b.total)].join(' · ');
  }

  const groups = $derived(
    tab === 'queue'
      ? ([['Running', ['running']], ['Waiting', ['waiting', 'paused']], ['Needs you', ['failed', 'interrupted']]] as const)
      : ([['', ['done', 'cancelled']]] as const),
  );

  function setTab(t: 'queue' | 'history') {
    tab = t;
    selId = null;
    store.set('wirephoto.transfers.tab', t);
  }

  const itemPct = (it: Item) => (it.size ? Math.round((100 * (it.sent || 0)) / it.size) : 0);
</script>

<div class="drawer" role="region" aria-label="Transfers">
  <header class="drawer-h">
    <span class="title"><Icon name="upload" size={14} />Transfers</span>
    <div class="dtabs" role="tablist">
      <button class:on={tab === 'queue'} type="button" role="tab" aria-selected={tab === 'queue'} onclick={() => setTab('queue')}>Queue{#if live.length}<em>{live.length}</em>{/if}</button>
      <button class:on={tab === 'history'} type="button" role="tab" aria-selected={tab === 'history'} onclick={() => setTab('history')}>History</button>
    </div>
    <span class="grow"></span>
    {#if s.running}<span class="t2 num hide-s" style="font-size: 11px">{bytes(s.bytesSent)} of {bytes(s.bytesTotal)}{s.rate ? ' · ' + rate(s.rate) : ''}</span>{/if}
    {#if tab === 'history' && jobs.length}<button class="btn sm ghost" type="button" title="Forget the finished uploads" onclick={clearHistory}>Clear history</button>{/if}
    <button class="ibtn" type="button" aria-label="Close" onclick={() => (ui.drawer = false)}><Icon name="x" size={14} /></button>
  </header>
  <div class="drawer-b">
    <div class="drawer-list">
      {#each groups as [label, states] (label)}
        {@const js = jobs.filter((j) => (states as readonly string[]).includes(j.state))}
        {#if js.length}
          {#if label}<div class="dgroup">{label}</div>{/if}
          {#each js as j (j.id)}
            {@const b = jobBytes(j)}
            {@const c = counts(j)}
            <button class="job" class:on={sel?.id === j.id} class:failed={j.state === 'failed'} type="button" onclick={() => (selId = j.id)}>
              <span class="top"><span class="nm">{j.title} <em>→ {j.where}</em></span><b>{c.uploaded + c.skipped + c.copied} / {j.items.length}</b></span>
              {#if j.state !== 'done' && j.state !== 'cancelled'}
                <span class="track" class:warn={j.state === 'failed'}><i style:width="{pct(b.sent, b.total)}%" style:background={j.state === 'failed' ? 'var(--danger-text)' : undefined}></i></span>
              {/if}
              <span class="sub">{sub(j)}</span>
            </button>
          {/each}
        {/if}
      {/each}
    </div>
    <div class="drawer-detail">
      {#if sel}
        {@const b = jobBytes(sel)}
        <div style="display: flex; flex-direction: column; gap: 4px; margin-bottom: 10px">
          <h3 style="font-size: 13px; font-weight: 600">{sel.title} → {sel.where}</h3>
          <p class="hint" style="font-size: 11.5px">{STATE[sel.state] || sel.state} · {sel.items.length} {sel.items.length === 1 ? 'file' : 'files'}, {bytes(b.total)} · added {when(sel.created)}{sel.state === 'interrupted' ? ' · upload the same files again to go on: what already arrived is not sent twice' : ''}</p>
          <div style="display: flex; gap: 6px; margin-top: 6px; flex-wrap: wrap">
            {#if sel.state === 'running' || sel.state === 'waiting'}<button class="btn sm" type="button" onclick={() => pause(sel)}><Icon name="pause" size={14} />Pause</button>{/if}
            {#if sel.state === 'paused' || sel.state === 'failed' || sel.state === 'interrupted'}<button class="btn sm" type="button" onclick={() => resume(sel)}><Icon name="play" size={14} />{sel.state === 'failed' ? 'Retry the failed' : 'Resume'}</button>{/if}
            {#if LIVE.includes(sel.state) && sel.state !== 'failed'}<button class="btn sm ghost" type="button" onclick={() => cancel(sel)}>Cancel the rest</button>{/if}
            {#if sel.dest.folder}<button class="btn sm ghost" type="button" onclick={() => { ui.drawer = false; navigate('/folders/' + sel.dest.folder); }}>Show the folder</button>{/if}
            {#if !LIVE.includes(sel.state) || sel.state === 'failed' || sel.state === 'interrupted'}<button class="btn sm ghost" type="button" onclick={() => remove(sel)}>Remove from the list</button>{/if}
          </div>
        </div>
        <div>
          {#each sel.items as it (it.rel)}
            <div class="lt-file">
              <span class="nm" title={it.rel}>{it.rel}</span>
              <span class="sz">{bytes(it.size)}</span>
              <span class="st">
                {#if it.state === 'sending'}
                  {#if it.stalls}<em class="stall" title="The connection stopped moving and was retried">retried after {it.stalls === 1 ? 'a stall' : it.stalls + ' stalls'}</em>{/if}
                  <span class="track"><i style:width="{itemPct(it)}%"></i></span><span class="num">{itemPct(it)}%</span>
                {:else if it.state === 'done'}
                  <span class="ok">Uploaded</span>{#if it.result && it.result !== it.name}<em>as {it.result}</em>{/if}{#if it.stalls}<em class="stall">retried after {it.stalls === 1 ? 'a stall' : it.stalls + ' stalls'}</em>{/if}
                {:else if it.state === 'skipped'}
                  <span class="skip">Already there</span>
                {:else if it.state === 'copied'}
                  <span class="ok">Copied on the server</span>
                {:else if it.state === 'failed'}
                  <span class="err" title={it.error || ''}>{it.error || 'Failed'}</span>
                {:else if it.state === 'cancelled'}
                  <span class="skip">Cancelled</span>
                {:else if it.state === 'hashing'}
                  <span>Reading</span>
                {:else if it.state === 'checking'}
                  <span>Checking the destination</span>
                {:else}
                  <span>Waiting</span>
                {/if}
              </span>
            </div>
          {/each}
        </div>
      {:else}
        <p class="hint">{tab === 'queue' ? 'Nothing is uploading. Drop files or a folder anywhere, or use Upload in the toolbar.' : 'Finished uploads stay here for 30 days.'}</p>
      {/if}
    </div>
  </div>
</div>

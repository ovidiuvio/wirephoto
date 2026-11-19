<script lang="ts">
  // The server overview (1.13): what `wirephoto status` prints, as a page that updates itself every 2 s while it is
  // open. Reading it does not count as API activity, so it never holds background work back.
  import Icon from '../components/Icon.svelte';
  import Sparkline from '../components/Sparkline.svelte';
  import { api, type AuditRow } from '../lib/api';
  import { ago, bytes, clock, compact, duration, n, pct, rate, uptime } from '../lib/format';
  import { status, watchStatus, type LibStatus } from '../lib/status.svelte';
  import { ui } from '../lib/ui.svelte';
  import { fail, toast } from '../lib/toast.svelte';

  $effect(() => watchStatus());

  // Pause and resume background work (reading files, previews, hashing); requests are served either way.
  let pausing = $state(false);
  async function togglePause() {
    if (!status.live) return;
    pausing = true;
    const was = status.live.paused;
    try {
      const r = was ? await api.resume() : await api.pause();
      status.live.paused = r.paused;
      toast({ title: r.paused ? 'Background work paused' : 'Background work resumed', message: r.paused ? 'Until resumed, also across restarts. Requests and changes on disk are still served and indexed.' : 'Previews and hashing go on from where they were.' });
    } catch (e) {
      fail('Could not ' + (was ? 'resume' : 'pause'), e);
    } finally {
      pausing = false;
    }
  }

  let audit = $state<AuditRow[] | null>(null);
  let auditError = $state<string | null>(null);
  async function loadAudit() {
    try {
      audit = (await api.audit({ since: 7 * 86400, limit: 8 })).items.slice().sort((a, b) => b.time - a.time).slice(0, 8);
      auditError = null;
    } catch (e) {
      auditError = (e as Error).message;
    }
  }
  $effect(() => {
    void loadAudit();
    const t = setInterval(loadAudit, 15000);
    return () => clearInterval(t);
  });

  $effect(() => {
    ui.scope = { name: 'Server overview', count: '' };
  });

  const s = $derived(status.server);
  const live = $derived(status.live);
  const hist = $derived(status.history);

  function stages(l: LibStatus) {
    const st = l.stages;
    if (!st) return [];
    const out: { name: string; pct: number; done: boolean; note: string }[] = [];
    if (st.state === 'scanning') out.push({ name: 'Reading', pct: 50, done: false, note: n(st.listed) + ' found' + (st.list_rate ? ' · ' + compact(st.list_rate) + '/s' : '') });
    else out.push({ name: 'Reading', pct: 100, done: true, note: 'done' });
    if (st.facts_pending) out.push({ name: 'Facts', pct: pct(st.files - st.facts_pending, st.files), done: false, note: n(st.facts_pending) + ' left' + left(st.facts_pending, st.facts_rate) });
    const ptotal = st.previews_done + st.previews_pending + st.previews_failed + st.not_previewable;
    if (st.pregenerate) {
      const pending = st.previews_pending;
      out.push({
        name: 'Previews',
        pct: pct(st.previews_done + st.not_previewable, ptotal),
        done: !pending,
        note: pending ? n(pending) + ' left' + left(pending, st.previews_rate) : 'done' + (st.not_previewable ? ' · ' + n(st.not_previewable) + ' not previewable' : '') + (st.previews_failed ? ' · ' + n(st.previews_failed) + ' failed' : ''),
      });
    }
    out.push({
      name: 'Hashing',
      pct: pct(st.files - st.hashes_pending, st.files),
      done: !st.hashes_pending,
      note: st.hashes_pending ? n(st.hashes_pending) + ' left' + left(st.hashes_pending, st.hashes_rate) : 'done' + (st.hash_failed ? ' · ' + n(st.hash_failed) + ' could not be read' : ''),
    });
    return out;
  }

  function left(count: number, r: number) {
    if (status.live?.paused) return ' · paused';
    if (!r) return '';
    return ' · ' + compact(r) + '/s · ' + duration(count / r);
  }

  function libMeta(l: LibStatus) {
    const c = l.contents;
    const parts: string[] = [];
    if (c) parts.push(n(c.images + c.raws + c.videos) + ' photos and videos', bytes(c.bytes));
    parts.push(l.watching ? 'watching live' + (l.watched_folders ? ', ' + n(l.watched_folders) + ' folders' : '') : 'polling every ' + l.poll_seconds + ' s');
    if (l.read_only) parts.push('read-only');
    return parts.join(' · ');
  }

  const requests = $derived(s ? s.requests.reduce((a, r) => a + r.count, 0) : 0);
  const kinds = $derived.by(() => {
    if (!s || !requests) return '';
    return s.requests
      .filter((r) => r.count)
      .sort((a, b) => b.count - a.count)
      .slice(0, 3)
      .map((r) => r.kind + ' ' + Math.round((100 * r.count) / requests) + '%')
      .join(' · ');
  });
  const previewP95 = $derived(s ? Math.max(0, ...s.requests.filter((r) => r.kind.startsWith('preview')).map((r) => r.p95_ms)) : 0);
  const sent = $derived(s ? s.requests.reduce((a, r) => a + r.bytes, 0) : 0);
  const served = $derived(s ? s.served_memory + s.served_disk + s.rendered : 0);
  const mem = $derived(s?.memory_cache || [0, 0, 0]);
  const cacheTotal = $derived(s ? Math.max(1, ...s.cache_sizes.map((c) => c.bytes)) : 1);
  const problems = $derived(s ? [...s.problems].sort((a, b) => b.time - a.time) : []);
  const renders = $derived(s ? [...s.renders].sort((a, b) => b.count - a.count) : []);
  const busy = $derived(s?.libraries.some((l) => l.stages && (l.stages.state === 'scanning' || l.stages.previews_pending || l.stages.hashes_pending)));

  const pkg = (p: string) => p.replace(/^wirephoto::?/, '') || 'server';
</script>

<div class="scroll">
  <div class="page">
    <div style="display: flex; align-items: center; gap: 12px; flex-wrap: wrap">
      <div>
        <h1 class="h1">Server overview</h1>
        <div class="hint num">
          {#if s}wirephoto {s.version} · up {uptime((live?.now || s.time) - s.started)} · {live?.listen}{live?.tls ? ' · TLS' : ' · plain HTTP'} · updates every 2 s{:else if status.starting}The server is starting…{:else if status.error}{status.error}{:else}Reading…{/if}
        </div>
      </div>
      <span class="grow"></span>
      {#if live?.paused}<span class="pill warn" title="wirephoto resume starts it again">BACKGROUND WORK PAUSED</span>{:else if s?.yielding}<span class="pill" title="Background work waits until the API has been idle for {s.yield_seconds} s">YIELDING TO REQUESTS</span>{:else if busy}<span class="pill acc">WORKING</span>{:else if s}<span class="pill ok">UP TO DATE</span>{/if}
      {#if live}
        <button class="btn" type="button" disabled={pausing} onclick={togglePause}><Icon name={live.paused ? 'play' : 'pause'} size={14} />{live.paused ? 'Resume background work' : 'Pause background work'}</button>
      {/if}
    </div>

    {#if !s}
      <div class="empty"><span class="spinner"></span></div>
    {:else}
      <div class="tiles">
        <div class="stat"><span class="slabel">Requests</span><span class="v">{status.rps < 10 ? status.rps.toFixed(1) : Math.round(status.rps)}/s</span><span class="s">{kinds || n(requests) + ' since start'}</span><Sparkline values={hist.slice(1).map((h, i) => Math.max(0, h.requests - hist[i].requests))} /></div>
        <div class="stat"><span class="slabel">Preview p95</span><span class="v">{previewP95} ms</span><span class="s">{served ? Math.round((100 * (s.served_memory + s.served_disk)) / served) + '% from the cache · ' + n(s.rendered) + ' made' : 'none served yet'}</span><Sparkline values={hist.map((h) => h.p95)} /></div>
        <div class="stat"><span class="slabel">Sent</span><span class="v">{rate(status.bps) || '0 B/s'}</span><span class="s">{bytes(sent)} since start · {s.change_feeds} live {s.change_feeds === 1 ? 'feed' : 'feeds'}</span><Sparkline values={hist.slice(1).map((h, i) => Math.max(0, h.bytes - hist[i].bytes))} /></div>
        <div class="stat"><span class="slabel">Preview cache</span><span class="v">{bytes(s.cache_bytes)}</span><span class="s">of {bytes(s.cache_budget)} · memory {bytes(mem[1])} of {bytes(mem[2])}</span><div class="track" style="margin-top: 10px"><i style:width="{pct(s.cache_bytes, s.cache_budget)}%"></i></div></div>
      </div>

      <section class="box">
        <h2>Background work<a class="tbtn" href="/settings/libraries">Libraries</a></h2>
        {#each s.libraries as l (l.id)}
          <div class="lib">
            <div class="top"><span class="state-dot" class:off={!!l.offline} class:warn={!l.offline && !l.watching}></span>{l.name}<span class="t3 num ell" style="font-weight: 400; font-size: 11px">{libMeta(l)}</span></div>
            {#if l.offline}
              <div class="note err" style="margin: 6px 0"><Icon name="alert" /><span>{l.name} is offline: {l.offline}. It comes back by itself when the share is mounted again.</span></div>
            {/if}
            {#if l.held}
              <div class="note" style="margin: 6px 0"><Icon name="alert" /><span>{n(l.held[0])} of {n(l.held[1])} entries gone from the disk are held, since {ago(l.held[2])}: more than half the library looks like storage that went away. <span class="mono">wirephoto accept-deletions</span> lets them go.</span></div>
            {/if}
            {#each stages(l) as st (st.name)}
              <div class="stage"><span class="t2">{st.name}</span><div class="track" class:ok={st.done}><i style:width="{st.pct}%"></i></div><span class="num t2 r3" style="text-align: right">{st.note}</span></div>
            {/each}
            {#if !l.watching && l.watch_note}<p class="hint" style="font-size: 11px">{l.watch_note}</p>{/if}
          </div>
        {/each}
        {#if !s.libraries.length}<p class="hint">No libraries.</p>{/if}
      </section>

      <div class="two">
        <section class="box">
          <h2>Preview cache</h2>
          <div class="hint num" style="margin-bottom: 8px">{bytes(s.cache_bytes)} of {bytes(s.cache_budget)} on disk · memory {bytes(mem[1])} of {bytes(mem[2])}, {n(mem[0])} previews{s.evicted_bytes ? ' · ' + bytes(s.evicted_bytes) + ' evicted' : ''}</div>
          {#each [...s.cache_sizes].sort((a, b) => a.size - b.size) as z (z.size)}
            <div class="sz"><span class="num">{z.size}</span><div class="track"><i style:width="{Math.max(2, (100 * z.bytes) / cacheTotal)}%"></i></div><span class="num t2" style="text-align: right">{n(z.count)} · {bytes(z.bytes)}</span></div>
          {/each}
          {#if s.previews_by_size.length}
            <div class="tbl-box" style="margin-top: 10px"><table class="tbl">
              <thead><tr><th>Served</th><th class="r">Memory</th><th class="r">Disk</th><th class="r">Made</th><th class="r">Not cached</th></tr></thead>
              <tbody>{#each s.previews_by_size as p (p.size)}<tr><td class="num">{p.size}</td><td class="r">{n(p.memory)}</td><td class="r">{n(p.disk)}</td><td class="r">{n(p.rendered + p.from_cached)}</td><td class="r">{n(p.not_cached)}</td></tr>{/each}</tbody>
            </table></div>
          {/if}
        </section>

        <section class="box">
          <h2>Decoding</h2>
          {#if renders.length}
            <div class="tbl-box"><table class="tbl">
              <thead><tr><th>Type</th><th>Decoder</th><th class="r">Size</th><th class="r">Made</th><th class="r">p50</th><th class="r">p95</th></tr></thead>
              <tbody>
                {#each renders.slice(0, 8) as r (r.purpose + r.kind + r.decoder + r.size)}
                  <tr title="{r.purpose === 'ahead' ? 'Made ahead' : 'Asked for'}: waiting {r.wait_ms} ms, decoding {r.decode_ms} ms, finishing {r.finish_ms} ms on average">
                    <td>{r.kind.toUpperCase()}</td><td class="t2">{r.decoder}{r.purpose === 'ahead' ? ' · ahead' : ''}</td><td class="r">{r.size}</td><td class="r">{n(r.count)}{r.failed ? ' · ' + n(r.failed) + ' failed' : ''}</td><td class="r">{r.p50_ms} ms</td><td class="r">{r.p95_ms} ms</td>
                  </tr>
                {/each}
              </tbody>
            </table></div>
          {:else}<p class="hint">Nothing decoded since the server started.</p>{/if}
          <div class="kv" style="padding: 10px 0 0; grid-template-columns: 70px minmax(0, 1fr)">
            <span class="k">GPU</span><span class="v wrap">{s.gpu || '—'}{s.gpu_decoded ? ' · ' + n(s.gpu_decoded) + ' decoded' : ''}{s.gpu_fell_back ? ', fell back to the CPU ' + n(s.gpu_fell_back) + ' times' : ''}</span>
            <span class="k">ffmpeg</span><span class="v wrap">{s.ffmpeg}</span>
            <span class="k">HEIC</span><span class="v wrap">{s.heic_route}</span>
            <span class="k">Workers</span><span class="v wrap">{s.workers}, {s.background} for background work · {n(s.workers_started)} started{s.workers_lost ? ', ' + n(s.workers_lost) + ' lost' : ''}</span>
          </div>
        </section>

        <section class="box">
          <h2>Processes and storage</h2>
          {#if live?.processes?.length}
            <div class="tbl-box"><table class="tbl">
              <thead><tr><th>Role</th><th class="r">Count</th><th class="r">CPU</th><th class="r">Memory</th></tr></thead>
              <tbody>{#each live.processes as p (p.role)}<tr><td>{p.role}</td><td class="r">{p.processes}</td><td class="r">{Math.round(p.cpu_percent)}%</td><td class="r">{bytes(p.rss)}</td></tr>{/each}</tbody>
            </table></div>
          {/if}
          {#if live}
            <div class="kv" style="padding: 10px 0 0; grid-template-columns: 110px minmax(0, 1fr)">
              <span class="k">Data folder</span><span class="v mono ell" title={live.data_dir}>{live.data_dir}</span>
              {#if live.data_disk}<span class="k">Its disk</span><span class="v num">{bytes(live.data_disk[0])} free of {bytes(live.data_disk[1])}</span>{/if}
              <span class="k">Index</span><span class="v num">{bytes(live.index_bytes)} · WAL {bytes(live.wal_bytes)}</span>
              <span class="k">Cache files</span><span class="v num">{bytes(live.cache_file_bytes)}</span>
              <span class="k">Logs</span><span class="v num">{bytes(live.logs_bytes)}</span>
              <span class="k">Unfinished uploads</span><span class="v num">{bytes(live.unfinished_upload_bytes)}{s.uploads.open ? ' · ' + n(s.uploads.open) + ' open' : ''}</span>
              {#each s.libraries as l, i (l.id)}
                {@const d = live.library_disks[i]}
                {#if d}<span class="k ell">{l.name}</span><span class="v num">{bytes(d[0])} free of {bytes(d[1])}</span>{/if}
              {/each}
            </div>
          {/if}
        </section>

        <section class="box" id="problems">
          <h2>Problems{#if problems.length}<span class="pill" class:err={problems.some((p) => p.level === 'ERROR')} class:warn={!problems.some((p) => p.level === 'ERROR')} style="margin-left: 4px">{problems.length}</span>{/if}</h2>
          {#each problems.slice(0, 8) as p (p.time + p.message)}
            <div class="prob">
              <span style:color={p.level === 'ERROR' ? 'var(--error)' : 'var(--warn)'}><Icon name="alert" /></span>
              <div class="grow"><b style="font-weight: 500">{p.message}</b><div class="hint" style="font-size: 11px">{pkg(p.target)}{p.repeats > 1 ? ' · ' + n(p.repeats) + ' times' : ''}</div></div>
              <span class="c">{ago(p.time)}</span>
            </div>
          {/each}
          {#if !problems.length}<p class="hint">No warnings or errors since the server started.</p>{/if}
        </section>
      </div>

      <section class="box">
        <h2>Requests by kind</h2>
        <div class="tbl-box"><table class="tbl">
          <thead><tr><th>Kind</th><th class="r">Count</th><th class="r">Errors</th><th class="r">p50</th><th class="r">p95</th><th class="r">Max</th><th class="r">Out</th><th class="r">In</th></tr></thead>
          <tbody>
            {#each [...s.requests].sort((a, b) => b.count - a.count) as r (r.kind)}
              <tr><td>{r.kind}</td><td class="r">{n(r.count)}</td><td class="r" class:err-text={r.server_errors > 0}>{r.client_errors + r.server_errors ? n(r.client_errors) + ' / ' + n(r.server_errors) : '—'}</td><td class="r">{r.p50_ms} ms</td><td class="r">{r.p95_ms} ms</td><td class="r">{r.max_ms} ms</td><td class="r">{bytes(r.bytes)}</td><td class="r">{bytes(r.bytes_in)}</td></tr>
            {/each}
          </tbody>
        </table></div>
      </section>
    {/if}

    <section class="box">
      <h2>Audit trail<a class="tbtn" href="/activity">All activity</a></h2>
      {#if auditError}<div class="note err"><Icon name="alert" /><span>{auditError}</span></div>
      {:else if !audit}<span class="spinner"></span>
      {:else if !audit.length}<p class="hint">Nothing in the last 7 days.</p>
      {:else}
        <div class="tbl-box"><table class="tbl">
          <thead><tr><th>When</th><th>Who</th><th>What</th><th>Detail</th><th class="r">Status</th></tr></thead>
          <tbody>
            {#each audit as a, k (k)}
              <tr><td class="num" style="white-space: nowrap">{clock(a.time)}</td><td style="white-space: nowrap">{a.user || (a.key ? 'key ' + a.key : 'server')}</td><td style="white-space: nowrap">{a.op}</td><td class="t2"><span class="ell" style="display: block; max-width: 520px" title={a.detail}>{a.detail || a.path}</span></td><td class="r" class:err-text={a.status >= 400}>{a.status || '—'}</td></tr>
            {/each}
          </tbody>
        </table></div>
      {/if}
    </section>
  </div>
</div>

<style>
  .tiles {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 12px;
  }
  .two {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 16px;
  }
  .lib {
    padding: 6px 0 10px;
  }
  .lib + .lib {
    border-top: 1px solid rgba(255, 255, 255, 0.06);
    padding-top: 12px;
  }
  .lib .top {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    font-weight: 600;
    margin-bottom: 4px;
    min-width: 0;
  }
  .prob {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    padding: 8px 0;
    font-size: 12px;
  }
  .prob + .prob {
    border-top: 1px solid rgba(255, 255, 255, 0.06);
  }
  .prob .c {
    margin-left: auto;
    font-size: 11px;
    color: var(--text-3);
    white-space: nowrap;
  }
  .sz {
    display: grid;
    grid-template-columns: 52px minmax(0, 1fr) 150px;
    align-items: center;
    gap: 10px;
    font-size: 12px;
    padding: 4px 0;
  }
  @media (max-width: 1100px) {
    .two {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  @media (max-width: 767px) {
    .tiles {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>

<script lang="ts">
  // Settings › Libraries (1.12.1), read-only for now: each library with its owner and who sees it, contents, state
  // and background progress. They are the [[library]] blocks of wirephoto.toml; managing them here comes later.
  import Icon from '../../components/Icon.svelte';
  import { api, type AdminLibrary, type Library } from '../../lib/api';
  import { bytes, n, pct } from '../../lib/format';
  import { isAdmin, session } from '../../lib/session.svelte';
  import { status, watchStatus, type LibStatus } from '../../lib/status.svelte';

  let admin = $state<AdminLibrary[] | null>(null);
  let error = $state<string | null>(null);

  $effect(() => {
    if (!isAdmin()) return;
    api.adminLibraries().then((r) => (admin = r.items), (e) => (error = (e as Error).message));
    return watchStatus();
  });

  const rows = $derived<(Library & Partial<AdminLibrary>)[]>(admin || session.libraries);
  const st = (id: string): LibStatus | undefined => status.server?.libraries.find((l) => l.id === id);

  function who(l: Library & Partial<AdminLibrary>): string {
    if (l.visibility === 'private') return 'Private to ' + (l.owner?.name || 'its owner');
    if (l.visibility === 'people') {
      const names = (l.people || []).map((p) => (p.name || p.id) + ' · ' + p.access);
      return names.length ? names.join(', ') : 'Some people';
    }
    const acc = l.everyoneAccess || (l.access === 'write' ? 'write' : 'read');
    return 'Everyone · ' + (acc === 'write' ? 'read and write' : 'read');
  }

  function stateOf(l: Library, s: LibStatus | undefined): { dot: string; text: string } {
    if (l.offline || s?.offline) return { dot: 'off', text: 'Offline' };
    if (status.live?.paused) return { dot: 'warn', text: 'Paused' };
    if (l.indexing || s?.stages?.state === 'scanning') return { dot: 'warn', text: 'Reading' };
    if (s?.stages && (s.stages.previews_pending || s.stages.hashes_pending)) return { dot: '', text: 'Working' };
    return { dot: '', text: 'Online' };
  }

  function work(l: Library, s: LibStatus | undefined): { pct: number; text: string } | null {
    if (l.indexing) return { pct: pct(l.indexing.done, l.indexing.total), text: l.indexing.state + ' ' + n(l.indexing.done) + ' of ' + n(l.indexing.total) };
    const g = s?.stages;
    if (!g) return null;
    if (g.state === 'scanning') return { pct: 30, text: n(g.listed) + ' found so far' };
    const ptotal = g.previews_done + g.previews_pending + g.previews_failed + g.not_previewable;
    const pv = g.pregenerate && ptotal ? pct(g.previews_done + g.not_previewable, ptotal) : 100;
    const hs = g.files ? pct(g.files - g.hashes_pending, g.files) : 100;
    if (pv < 100) return { pct: pv, text: 'Previews ' + pv + '%' + (hs < 100 ? ' · hashing ' + hs + '%' : '') };
    if (hs < 100) return { pct: hs, text: 'Hashing ' + hs + '%' };
    return { pct: 100, text: 'Up to date' };
  }
</script>

<h1 class="h1">Libraries</h1>
<p class="lead">Folders wirephoto serves, each shared with everyone, with some people, or private to its owner. Files stay where they are; wirephoto never moves or renames anything on its own. For now libraries are the <span class="mono">[[library]]</span> blocks of wirephoto.toml.</p>
{#if error}<div class="note err" style="margin-bottom: 12px"><Icon name="alert" /><span>{error}</span></div>{/if}
<div class="card">
  {#each rows as l (l.id)}
    {@const s = st(l.id)}
    {@const w = work(l, s)}
    {@const stt = stateOf(l, s)}
    <div class="librow">
      <Icon name={l.visibility === 'private' ? 'lock' : 'server'} size={20} class="t2" />
      <div style="min-width: 0">
        <b class="ell">{l.name} <span class="src toml" style="margin-left: 6px; vertical-align: 1px">wirephoto.toml</span>{#if l.readOnly}<span class="pill" style="margin-left: 6px; vertical-align: 1px">READ-ONLY</span>{/if}</b>
        <span class="m ell">{#if l.path}<span class="mono">{l.path}</span> · {/if}<span class="t2">{who(l)}</span>{#if l.owner} · owner {l.owner.name}{/if}</span>
      </div>
      <div class="hm" style="min-width: 0">
        {#if s?.contents}
          <span class="num" style="font-size: 12px">{n(s.contents.images + s.contents.raws + s.contents.videos)} photos and videos</span>
          <span class="m num">{bytes(s.contents.bytes)}{s.contents.raws ? ' · ' + n(s.contents.raws) + ' RAW' : ''}{s.contents.trash_files ? ' · ' + n(s.contents.trash_files) + ' in the trash' : ''}</span>
        {:else}
          <span class="m">{l.watch === 'live' ? 'Watching for changes' : 'Polling for changes'}</span>
          <span class="m">Trash kept {l.trashDays ? l.trashDays + ' days' : 'until emptied'}</span>
        {/if}
      </div>
      <div class="hm">
        {#if w}<div class="track"><i style:width="{w.pct}%"></i></div><span class="m num">{w.text}</span>{/if}
      </div>
      <div class="hm" style="display: flex; align-items: center; gap: 6px; font-size: 12px"><span class="state-dot {stt.dot}"></span>{stt.text}</div>
    </div>
    {#if l.offline || s?.offline}
      <div class="note err" style="margin: 0 14px 12px"><Icon name="alert" /><span>{l.name} is offline: {l.offline || s?.offline}. It comes back by itself when the share is mounted again.</span></div>
    {/if}
  {/each}
  {#if !rows.length}<p class="hint" style="padding: 16px">No libraries yet.</p>{/if}
</div>
{#if isAdmin()}
  <p class="hint" style="margin-top: 12px">Who sees each library, quotas, rescans and pausing come next. Background work stops and starts with <span class="mono">wirephoto pause</span> and <span class="mono">wirephoto resume</span>.</p>
{/if}

<style>
  .librow {
    display: grid;
    grid-template-columns: 28px minmax(0, 1.4fr) minmax(0, 1fr) 160px 100px;
    align-items: center;
    gap: 14px;
    padding: 12px 14px;
  }
  .librow + .librow {
    border-top: 1px solid rgba(255, 255, 255, 0.06);
  }
  .librow b {
    display: block;
    font-size: 13px;
    font-weight: 600;
  }
  .librow .m {
    display: block;
    font-size: 11px;
    color: var(--text-3);
    margin-top: 2px;
  }
  .src.toml {
    background: rgba(255, 179, 64, 0.1);
    color: #ffc46b;
  }
  @media (max-width: 767px) {
    .librow {
      grid-template-columns: 28px minmax(0, 1fr);
    }
    .librow .hm {
      display: none !important;
    }
  }
</style>

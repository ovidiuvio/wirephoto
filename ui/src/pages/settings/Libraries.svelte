<script lang="ts">
  // Settings › Libraries (1.12.1): each library with its owner and who sees it, contents, storage against its quota,
  // state and background progress. Admins add, change and detach them; owners say who sees theirs.
  import Icon from '../../components/Icon.svelte';
  import UsageBar from '../../components/UsageBar.svelte';
  import LibraryManage from './LibraryManage.svelte';
  import { api, type AdminLibrary, type Library } from '../../lib/api';
  import { bytes, n, pct } from '../../lib/format';
  import { isAdmin, session } from '../../lib/session.svelte';
  import { status, watchStatus, type LibStatus } from '../../lib/status.svelte';

  let admin = $state<AdminLibrary[] | null>(null);
  let error = $state<string | null>(null);

  function loadAdmin() {
    if (isAdmin()) api.adminLibraries().then((r) => (admin = r.items), (e) => (error = (e as Error).message));
  }
  $effect(() => {
    if (!isAdmin()) return;
    loadAdmin();
    return watchStatus();
  });

  let managing = $state<null | { lib: (Library & Partial<AdminLibrary>) | null }>(null);
  const mayManage = (l: Library) => isAdmin() || l.owner?.id === session.user?.id;
  // Usage (bytes, trash, quota) comes with the libraries list; admins' list is merged with it.
  const usageOf = (l: Library & Partial<AdminLibrary>) => l.usage || session.libraries.find((x) => x.id === l.id)?.usage;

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

<div style="display: flex; align-items: flex-start; gap: 12px">
  <div class="grow">
    <h1 class="h1">Libraries</h1>
    <p class="lead">Folders wirephoto serves, each shared with everyone, with some people, or private to its owner. Files stay where they are; wirephoto never moves or renames anything on its own.</p>
  </div>
  {#if isAdmin()}<button class="btn pri" type="button" onclick={() => (managing = { lib: null })}><Icon name="plus" size={14} />Add library</button>{/if}
</div>
{#if error}<div class="note err" style="margin-bottom: 12px"><Icon name="alert" /><span>{error}</span></div>{/if}
<div class="card">
  {#each rows as l (l.id)}
    {@const s = st(l.id)}
    {@const w = work(l, s)}
    {@const stt = stateOf(l, s)}
    <div class="librow">
      <Icon name={l.visibility === 'private' ? 'lock' : 'server'} size={20} class="t2" />
      <div style="min-width: 0">
        <b class="ell">{l.name}{#if l.personal}<span class="pill acc" style="margin-left: 6px; vertical-align: 1px">PERSONAL</span>{/if}{#if l.readOnly}<span class="pill" style="margin-left: 6px; vertical-align: 1px">READ-ONLY</span>{/if}</b>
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
        {#if usageOf(l)}{@const u = usageOf(l)!}<UsageBar used={u.bytes} quota={u.quota} compact />{/if}
        {#if w && w.pct < 100}<span class="m num">{w.text}</span>{/if}
      </div>
      <div class="hm" style="display: flex; align-items: center; gap: 6px; font-size: 12px"><span class="state-dot {stt.dot}"></span>{stt.text}</div>
      <div style="text-align: right">{#if mayManage(l)}<button class="btn sm ghost" type="button" onclick={() => (managing = { lib: l })}>Manage</button>{/if}</div>
    </div>
    {#if l.offline || s?.offline}
      <div class="note err" style="margin: 0 14px 12px"><Icon name="alert" /><span>{l.name} is offline: {l.offline || s?.offline}. It comes back by itself when the share is mounted again.</span></div>
    {/if}
  {/each}
  {#if !rows.length}<p class="hint" style="padding: 16px">No libraries yet.</p>{/if}
</div>
{#if isAdmin()}
  <p class="hint" style="margin-top: 12px">Pause and resume background work from Overview. Libraries in wirephoto.toml are kept as the file says; those added here are kept in the server’s state.</p>
{/if}

{#if managing}
  <LibraryManage lib={managing.lib} onclose={() => (managing = null)} onchanged={loadAdmin} />
{/if}

<style>
  .librow {
    display: grid;
    grid-template-columns: 28px minmax(0, 1.4fr) minmax(0, 1fr) 190px 90px 80px;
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

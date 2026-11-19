<script lang="ts">
  // The organising dialogs (1.3, 1.5): Add to albums (ticked if every selected photo is in it, half-ticked if some
  // are), New album from the selection, and Keywords. Loaded with the first use.
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import { api, previewUrl, type Collection, type Entry, type Keyword } from '../lib/api';
  import { n, plural } from '../lib/format';
  import { keywords as setKeywords, parsePath } from '../lib/organise.svelte';
  import { navigate } from '../lib/router.svelte';
  import { fail, toast } from '../lib/toast.svelte';
  import { ui } from '../lib/ui.svelte';

  const d = ui.dialog!;
  const entries: Entry[] = d.entries;
  const ids = entries.map((e) => e.id);
  const close = () => (ui.dialog = null);

  // ---- Add to albums ------------------------------------------------------------------------------------------
  let albums = $state<Collection[] | null>(null);
  let holding = $state<Record<string, number>>({});
  let want = $state<Record<string, 'add' | 'remove'>>({});
  let filter = $state('');
  let busy = $state(false);
  let newName = $state('');
  let error = $state('');

  if (d.kind === 'albums') {
    Promise.all([api.collections({ kind: 'album' }), api.holding(ids), api.sharedWithMe().catch(() => ({ items: [] as { id: string; role: string }[] }))]).then(
      ([c, h, sh]) => {
        // Albums one may add to: one's own, ones one edits, and ones shared with one as a contributor.
        const adds = new Set(sh.items.filter((x) => x.role === 'contributor' || x.role === 'editor').map((x) => x.id));
        albums = c.items.filter((a) => a.access === 'edit' || adds.has(a.id)).sort((a, b) => (a.updated < b.updated ? 1 : -1));
        holding = Object.fromEntries(h.items.map((x) => [x.id, x.count]));
      },
      (e) => {
        error = (e as Error).message;
        albums = [];
      },
    );
  }

  const tick = (a: Collection): 'on' | 'half' | 'off' => {
    const w = want[a.id];
    if (w === 'add') return 'on';
    if (w === 'remove') return 'off';
    const c = holding[a.id] || 0;
    return c >= ids.length ? 'on' : c > 0 ? 'half' : 'off';
  };

  function flip(a: Collection) {
    const s = tick(a);
    const had = holding[a.id] || 0;
    const next = s === 'on' ? 'remove' : 'add';
    // Back to where it started: no change to make.
    if ((next === 'add' && had >= ids.length) || (next === 'remove' && had === 0)) delete want[a.id];
    else want[a.id] = next;
  }

  const shown = $derived((albums || []).filter((a) => !filter.trim() || a.name.toLowerCase().includes(filter.trim().toLowerCase())));
  const changes = $derived(Object.entries(want));

  async function refreshCounts() {
    try {
      const r = await api.batch(ids.slice(0, 100).map((id) => ({ method: 'GET', path: '/v1/entries/' + encodeURIComponent(id) + '?include=albums' })));
      r.responses.forEach((x, i) => {
        if (x.status === 200 && typeof x.body?.albums === 'number') entries[i].albums = x.body.albums;
      });
    } catch {
      /* the counts catch up on the next listing */
    }
  }

  // Which of the photos each half-ticked album holds, so Undo puts back exactly what was there.
  async function members(): Promise<Map<string, Set<string>>> {
    const out = new Map<string, Set<string>>();
    const half = changes.filter(([id]) => (holding[id] || 0) > 0 && (holding[id] || 0) < ids.length);
    if (!half.length || ids.length > 100) return out;
    const r = await api.batch(ids.map((id) => ({ method: 'GET', path: '/v1/entries/' + encodeURIComponent(id) + '/collections' })));
    r.responses.forEach((x, i) => {
      for (const c of (x.body?.items || []) as Collection[]) {
        if (!out.has(c.id)) out.set(c.id, new Set());
        out.get(c.id)!.add(ids[i]);
      }
    });
    return out;
  }

  async function apply() {
    busy = true;
    const done: { a: Collection; op: 'add' | 'remove' }[] = [];
    const had = await members().catch(() => new Map<string, Set<string>>());
    const before = (id: string): string[] => ((holding[id] || 0) >= ids.length ? ids : (holding[id] || 0) === 0 ? [] : [...(had.get(id) || [])]);
    try {
      // One request per album: /v1/batch takes /v1/entries requests only.
      for (const [id, op] of changes) {
        const a = albums!.find((x) => x.id === id)!;
        if (op === 'add') await api.addItems(id, ids);
        else await api.removeItems(id, ids);
        done.push({ a, op });
      }
    } catch (e) {
      fail('Could not change the albums', e);
    }
    busy = false;
    close();
    if (!done.length) return;
    void refreshCounts();
    const added = done.filter((x) => x.op === 'add').map((x) => x.a.name);
    const removed = done.filter((x) => x.op === 'remove').map((x) => x.a.name);
    const what = entries.length === 1 ? '“' + entries[0].name + '”' : plural(entries.length, 'photo');
    toast({
      title: added.length ? 'Added ' + what + ' to ' + added.join(', ') : 'Removed ' + what + ' from ' + removed.join(', '),
      message: added.length && removed.length ? 'And removed from ' + removed.join(', ') + '.' : 'Albums hold references: the files stay where they are.',
      action: {
        label: 'Undo',
        run: async () => {
          try {
            for (const x of done) {
              const was = new Set(before(x.a.id));
              if (x.op === 'add') {
                const added = ids.filter((id) => !was.has(id));
                if (added.length) await api.removeItems(x.a.id, added);
              } else if (was.size) await api.addItems(x.a.id, [...was]);
            }
            void refreshCounts();
          } catch (e) {
            fail('Could not undo', e);
          }
        },
      },
      action2: done.length === 1 && added.length ? { label: 'Open', run: () => navigate('/albums/' + done[0].a.id) } : undefined,
    });
  }

  // ---- New album ----------------------------------------------------------------------------------------------
  let name = $state('');
  async function makeAlbum(e: Event, nm = name) {
    e.preventDefault();
    if (!nm.trim()) return;
    busy = true;
    error = '';
    try {
      const c = await api.createCollection({ kind: 'album', name: nm.trim(), items: ids });
      for (const x of entries) x.albums = (x.albums || 0) + 1;
      close();
      d.done?.(c);
      toast({
        title: 'Made “' + c.name + '” with ' + plural(ids.length, 'photo'),
        message: 'Share it, or keep adding from the gallery.',
        action: { label: 'Open', run: () => navigate('/albums/' + c.id) },
      });
    } catch (err) {
      error = (err as Error).message;
      busy = false;
    }
  }

  // ---- Keywords -----------------------------------------------------------------------------------------------
  let tree = $state<Keyword[]>([]);
  let kwText = $state('');
  if (d.kind === 'keywords') api.keywords().then((r) => (tree = r.items), () => {});

  const pathOf = (k: Keyword): string[] => {
    const out: string[] = [];
    let cur: Keyword | undefined = k;
    for (let g = 0; cur && g < 32; g++) {
      out.unshift(cur.name);
      cur = cur.parent === null ? undefined : tree.find((x) => x.id === cur!.parent);
    }
    return out;
  };
  const allPaths = $derived(tree.map((k) => ({ path: pathOf(k), count: k.count })));
  const onSelection = $derived.by(() => {
    const m = new Map<string, { path: string[]; n: number }>();
    for (const e of entries) for (const p of e.annotations?.keywords || []) {
      const k = p.join('/');
      const v = m.get(k) || { path: p, n: 0 };
      v.n++;
      m.set(k, v);
    }
    return [...m.values()].sort((a, b) => a.path.join('/').localeCompare(b.path.join('/')));
  });
  const matches = $derived.by(() => {
    const t = kwText.trim().toLowerCase();
    if (!t) return [];
    return allPaths.filter((p) => p.path.join(' › ').toLowerCase().includes(t)).slice(0, 8);
  });

  async function addKw(path: string[]) {
    if (!path.length) return;
    kwText = '';
    await setKeywords(entries, [path]);
  }
</script>

{#if d.kind === 'albums'}
  <Modal title={'Add ' + (entries.length === 1 ? '“' + entries[0].name + '”' : n(entries.length) + ' photos') + ' to albums'} onclose={close}>
    <p class="hint" style="margin: 0">A photo can be in any number of albums: ticking one adds a reference, never a copy. Ticked albums hold every selected photo; half-ticked, some of them.</p>
    {#if albums && albums.length > 6}<input class="inp" type="search" placeholder="Find an album" bind:value={filter} aria-label="Find an album" />{/if}
    <form class="newrow" onsubmit={(e) => makeAlbum(e, newName)}>
      <span class="pt"><Icon name="plus" /></span>
      <input class="inp" type="text" placeholder="New album…" aria-label="New album from these photos" bind:value={newName} />
      {#if newName.trim()}<button class="btn sm pri" type="submit" disabled={busy}>Make</button>{/if}
    </form>
    <div class="alist">
      {#if albums === null}
        <span class="spinner"></span>
      {:else}
        {#each shown as a (a.id)}
          {@const s = tick(a)}
          <button class="preset" class:on={s === 'on'} type="button" role="checkbox" aria-checked={s === 'on' ? 'true' : s === 'half' ? 'mixed' : 'false'} onclick={() => flip(a)}>
            <span class="pt">
              {#if s === 'on'}<Icon name="check" stroke={2.4} />{:else if s === 'half'}<Icon name="minus" stroke={2.4} />{:else if a.cover?.preview}<img src={a.cover.preview.replace('{size}', '160')} alt="" />{:else}<Icon name="albums" />{/if}
            </span>
            <b>{a.name}</b><span class="sub">{plural(a.count, 'photo')}{a.shared ? ' · shared' : ''}{!a.mine ? ' · ' + a.owner.name + '’s' : ''}{(holding[a.id] || 0) > 0 && !want[a.id] ? ' · holds ' + (holding[a.id] >= ids.length ? 'them' : n(holding[a.id]) + ' of them') : ''}</span>
          </button>
        {/each}
        {#if !shown.length}<p class="hint">{albums.length ? 'No album by that name.' : 'No albums yet: name one above.'}</p>{/if}
      {/if}
    </div>
    {#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
    <div class="mfoot"><button class="btn" type="button" onclick={close}>Cancel</button><button class="btn pri" type="button" disabled={busy || !changes.length} onclick={apply}>Done</button></div>
  </Modal>
{:else if d.kind === 'new-album'}
  <Modal title="New album from {plural(entries.length, 'photo')}" onclose={close}>
    <form style="display: contents" onsubmit={makeAlbum}>
      <div class="strip">
        {#each entries.slice(0, 5) as e (e.id)}
          {@const u = previewUrl(e, 320)}
          <div style:flex={e.media?.width && e.media.height ? e.media.width / e.media.height : 1.5} style:background-color={e.media?.color || 'var(--bg-tertiary)'}>{#if u}<img src={u} alt="" />{/if}</div>
        {/each}
      </div>
      <div class="field"><label for="na">Name</label><input id="na" class="inp" type="text" bind:value={name} required maxlength="200" /></div>
      <p class="hint" style="margin: 0">Made with the photos in it, in one step. They stay in their folders and their other albums.</p>
      {#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
      <div class="mfoot"><button class="btn" type="button" onclick={close}>Cancel</button><button class="btn pri" type="submit" disabled={busy || !name.trim()}>Make album</button></div>
    </form>
  </Modal>
{:else}
  <Modal title="Keywords · {entries.length === 1 ? entries[0].name : plural(entries.length, 'photo')}" onclose={close}>
    <p class="hint" style="margin: 0">Paths like <span class="mono">Travel/Portugal/Lisbon</span>. Everyone who sees these photos sees their keywords; lith and lithmakase read the same ones.</p>
    <form style="display: contents" onsubmit={(e) => { e.preventDefault(); void addKw(parsePath(kwText)); }}>
      <div class="field" style="position: relative">
        <input class="inp" type="text" placeholder="Add a keyword" aria-label="Add a keyword" bind:value={kwText} autocomplete="off" />
        {#if matches.length}
          <div class="menu" style="left: 0; right: 0; top: 36px">
            {#each matches as m (m.path.join('/'))}
              <button class="mi" type="button" onclick={() => addKw(m.path)}><Icon name="tag" /><span class="grow ell">{m.path.join(' › ')}</span><span class="t3 num">{n(m.count)}</span></button>
            {/each}
          </div>
        {/if}
      </div>
    </form>
    <div class="kw">
      {#each onSelection as k (k.path.join('/'))}
        <span class="kwchip" title={k.path.join(' › ')}>{k.path.join(' › ')}{#if entries.length > 1}<em>{k.n === entries.length ? 'all' : k.n}</em>{/if}<button type="button" aria-label="Remove {k.path.join(' › ')}" onclick={() => setKeywords(entries, [], [k.path])}><Icon name="x" size={12} /></button></span>
      {/each}
      {#if !onSelection.length}<span class="t3" style="font-size: 12px">No keywords yet.</span>{/if}
    </div>
    <div class="mfoot"><button class="btn pri" type="button" onclick={close}>Done</button></div>
  </Modal>
{/if}

<style>
  .alist {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 46vh;
    overflow-y: auto;
  }
  .alist .pt img {
    width: 32px;
    height: 32px;
    object-fit: cover;
    border-radius: 6px;
  }
  .alist .pt {
    overflow: hidden;
  }
  .newrow {
    display: grid;
    grid-template-columns: 32px minmax(0, 1fr) auto;
    gap: 10px;
    align-items: center;
    padding: 0 10px 0 8px;
  }
  .newrow .pt {
    width: 32px;
    height: 32px;
    border-radius: 6px;
    background: rgba(var(--accent-rgb), 0.12);
    color: var(--accent);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .strip {
    display: flex;
    gap: 4px;
    height: 72px;
    border-radius: 6px;
    overflow: hidden;
  }
  .strip > div {
    min-width: 0;
    overflow: hidden;
  }
  .strip img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .kw {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .kwchip {
    height: 24px;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 0 4px 0 10px;
    border-radius: 12px;
    background: rgba(255, 255, 255, 0.06);
    font-size: 11.5px;
  }
  .kwchip em {
    font-style: normal;
    font-size: 10px;
    color: var(--text-3);
  }
  .kwchip button {
    border: 0;
    background: none;
    color: var(--text-3);
    width: 18px;
    height: 18px;
    border-radius: 9px;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
  }
  .kwchip button:hover {
    background: var(--surface-hover);
    color: var(--text-1);
  }
</style>

<script lang="ts">
  // One album (1.5): its cover as a banner, title and description edited in place, its photos in the same justified
  // grid, in its order (custom: drag to reorder). Upload lands in its landing folder and joins it. A smart album shows
  // its rules, edited with a live count. Share opens the share dialog (1.7).
  import Icon from '../components/Icon.svelte';
  import Modal from '../components/Modal.svelte';
  import Popover from '../components/Popover.svelte';
  import PhotoGrid from '../components/PhotoGrid.svelte';
  import SelectionBar from '../components/SelectionBar.svelte';
  import InfoPanel from '../components/InfoPanel.svelte';
  import FolderPicker from '../components/FolderPicker.svelte';
  import ShareDialog from '../components/ShareDialog.svelte';
  import { api, type Collection, type Entry } from '../lib/api';
  import { n, plural, shortDate } from '../lib/format';
  import { navigate, router, setQuery } from '../lib/router.svelte';
  import { anchor, clear, selection } from '../lib/selection.svelte';
  import { focusPos, INCLUDE, patchAnnotations } from '../lib/organise.svelte';
  import { onAnnotation, onChange, onCollection, onFilled } from '../lib/changes.svelte';
  import { fail, toast } from '../lib/toast.svelte';
  import { openViewer, toggleInfo, ui } from '../lib/ui.svelte';
  import { feature } from '../lib/session.svelte';
  import { transfers } from '../lib/transfers.svelte';
  import { untrack } from 'svelte';

  let { id }: { id: string } = $props();

  let album = $state<Collection | null>(null);
  let all = $state<Collection[]>([]);
  let items = $state<Entry[]>([]);
  let next = $state<string | undefined>(undefined);
  let loading = $state(true);
  let more = $state(false);
  let error = $state<string | null>(null);
  let sharing = $state(false);
  let seq = 0;

  const sortParam = $derived(router.page.query.get('sort'));
  const sort = $derived(sortParam || album?.sort || 'taken');
  const editable = $derived(!!album && album.access === 'edit');
  const isAlbum = $derived(album?.kind === 'album');

  async function loadAlbum() {
    try {
      const c = await api.collection(id);
      if (c.kind === 'set') {
        navigate('/albums?set=' + c.id, { replace: true });
        return;
      }
      album = c;
      api.collections().then((r) => (all = r.items), () => {});
    } catch (e) {
      error = (e as Error).message;
      loading = false;
    }
  }

  async function loadItems(reset = true) {
    const my = reset ? ++seq : seq;
    if (reset) {
      loading = true;
      next = undefined;
    } else {
      if (more || !next) return;
      more = true;
    }
    try {
      const page = await api.items(id, { include: INCLUDE, limit: 500, cursor: reset ? undefined : next, ...(sortParam ? { sort: sortParam } : {}) });
      if (my !== seq) return;
      items = reset ? page.items : [...items, ...page.items];
      next = page.next;
      error = null;
    } catch (e) {
      if (my === seq) error = (e as Error).message;
    } finally {
      if (my === seq) {
        loading = false;
        more = false;
      }
    }
  }

  $effect(() => {
    void id;
    untrack(() => {
      void loadAlbum();
    });
  });
  $effect(() => {
    void sortParam;
    void album?.rules;
    if (album) untrack(() => void loadItems(true));
  });

  // Uploads landing in its folder join it as they finish; a filled folder may change what a smart album holds.
  let again = 0;
  function soon() {
    clearTimeout(again);
    again = window.setTimeout(() => {
      void loadAlbum();
      void loadItems(true);
    }, 600);
  }
  $effect(() => {
    const a = onChange((c) => {
      if (album && (c.entry.parent === album.landing || items.some((e) => e.id === c.entry.id))) soon();
    });
    const b = onFilled((parents) => {
      if (album && items.some((e) => e.parent && parents.includes(e.parent))) soon();
    });
    const c = onAnnotation((x) => patchAnnotations(items, x));
    // The album itself changed elsewhere: renamed, reordered, photos added or removed by a member.
    const d = onCollection((x) => {
      if (x.id !== id) return;
      if (x.trashed) {
        toast({ kind: 'info', title: (album?.name || 'The album') + ' was deleted', message: 'It is in the album trash.' });
        navigate('/albums', { replace: true });
      } else if (album && (x.count !== album.count || x.sort !== album.sort || x.rules !== album.rules)) soon();
      else album = x;
    });
    return () => {
      a();
      b();
      c();
      d();
    };
  });

  // Uploads into it: read again as each job ends (the server adds the files as they are stored).
  const finished = $derived(transfers.jobs.filter((j) => j.dest.collection === id && (j.state === 'done' || j.state === 'failed')).map((j) => j.id + j.state).join());
  let seenFinished = '';
  $effect(() => {
    const f = finished;
    if (seenFinished && f !== seenFinished) untrack(soon);
    seenFinished = f || ' ';
  });

  $effect(() => {
    ui.scope = { name: album ? 'Albums › ' + album.name : 'Album', count: album ? plural(album.count, 'photo') : '' };
  });
  $effect(() => () => clear());

  const groups = $derived(items.length ? [{ key: 'album:' + id, label: '', count: items.length, aspect: 1.5, items }] : []);

  function open(e: Entry, order: Entry[]) {
    navigate(openViewer(order, e, location.pathname + location.search, album?.name || 'Album'));
  }

  async function reorder(ids: string[], before: string | null) {
    if (!album) return;
    const prev = items;
    const moving = items.filter((e) => ids.includes(e.id));
    const rest = items.filter((e) => !ids.includes(e.id));
    const at = before ? rest.findIndex((e) => e.id === before) : rest.length;
    items = [...rest.slice(0, at), ...moving, ...rest.slice(at)];
    try {
      await api.moveItems(album.id, ids, before);
    } catch (e) {
      items = prev;
      fail('Could not move them', e);
    }
  }

  // ---- editing ----
  let edit = $state<null | { kind: 'rename' | 'describe' | 'landing' | 'set' | 'rules' | 'caption'; text: string; busy: boolean; error: string; folder?: Entry | null; parent?: string; entry?: Entry; count?: string }>(null);

  async function save(e: Event) {
    e.preventDefault();
    if (!edit || !album) return;
    edit.busy = true;
    edit.error = '';
    try {
      if (edit.kind === 'caption' && edit.entry) {
        const cap = edit.text.trim() || null;
        await api.captionItem(album.id, edit.entry.id, cap);
        edit.entry.item = { ...(edit.entry.item || { position: 0 }), caption: cap };
      } else {
        const body: Record<string, unknown> =
          edit.kind === 'rename' ? { name: edit.text.trim() }
          : edit.kind === 'describe' ? { description: edit.text.trim() || null }
          : edit.kind === 'rules' ? { rules: edit.text.trim() }
          : edit.kind === 'set' ? { parent: edit.parent || null }
          : { landing: edit.folder?.id || null };
        album = await api.updateCollection(album.id, body);
      }
      edit = null;
    } catch (err) {
      if (edit) {
        edit.busy = false;
        edit.error = (err as Error).message;
      }
    }
  }

  async function setSort(s: string) {
    if (!album) return;
    if (editable) {
      try {
        album = await api.updateCollection(album.id, { sort: s });
        setQuery({ sort: null });
      } catch (e) {
        fail('Could not change the order', e);
      }
    } else setQuery({ sort: s });
  }

  async function remove() {
    if (!album) return;
    const a = album;
    try {
      await api.trashCollection(a.id);
      navigate(a.parent ? '/albums?set=' + a.parent : '/albums');
      toast({
        title: 'Moved “' + a.name + '” to the album trash',
        message: 'Its photos are untouched; it is kept for 30 days.',
        action: { label: 'Undo', run: async () => { await api.updateCollection(a.id, { trashed: false }).catch((e) => fail('Could not undo', e)); navigate('/albums/' + a.id); } },
      });
    } catch (e) {
      fail('Could not delete the album', e);
    }
  }

  let countSeq = 0;
  let countTimer = 0;
  function liveCount() {
    clearTimeout(countTimer);
    if (!edit || edit.kind !== 'rules') return;
    const q = edit.text.trim();
    const my = ++countSeq;
    countTimer = window.setTimeout(async () => {
      try {
        const r = await api.search({ q, limit: 200 });
        if (my === countSeq && edit) edit.count = (r.next ? n(r.items.length) + '+' : n(r.items.length)) + ' match' + (r.partial ? ' so far' : '');
      } catch (e) {
        if (my === countSeq && edit) edit.count = (e as Error).message;
      }
    }, 350);
  }

  const SORTS = [
    ['taken', 'Capture time, oldest first'],
    ['-taken', 'Capture time, newest first'],
    ['name', 'Name'],
    ['added', 'Order added'],
    ['custom', 'Custom (drag to reorder)'],
  ];

  const cover = $derived(album?.cover?.preview?.replace('{size}', '1280') || null);
  const sets = $derived(all.filter((c) => c.kind === 'set' && c.access === 'edit'));
  const infoEntry = $derived(anchor.id ? selection.get(anchor.id) || null : null);

  // A member's role in an album shared with them: contributors add photos and upload too.
  const contributes = $derived(editable || album?.role === 'contributor' || album?.role === 'editor');
  const canUpload = $derived(isAlbum && contributes);

  $effect(() => {
    ui.uploadAlbum = canUpload ? album : null;
    return () => (ui.uploadAlbum = null);
  });

  // The cover's focal point (1.5): dragged on the banner, kept as coverFocus "x,y", used wherever the cover shows.
  let focusing = $state(false);
  let focusXY = $state<[number, number]>([0.5, 0.5]);
  let focusDrag = false;
  function startFocus() {
    const m = /^([\d.]+),([\d.]+)$/.exec(String(album?.cover?.focus || ''));
    focusXY = m ? [+m[1], +m[2]] : [0.5, 0.5];
    focusing = true;
  }
  function focusAt(e: PointerEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    focusXY = [Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)), Math.max(0, Math.min(1, (e.clientY - r.top) / r.height))];
  }
  function focusDown(e: PointerEvent) {
    if (!focusing || (e.target as HTMLElement).closest('button, a')) return;
    focusDrag = true;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    focusAt(e);
  }
  function focusMove(e: PointerEvent) {
    if (focusing && focusDrag) focusAt(e);
  }
  async function focusUp() {
    if (!focusing || !focusDrag || !album) return;
    focusDrag = false;
    focusing = false;
    const v = focusXY[0].toFixed(3) + ',' + focusXY[1].toFixed(3);
    try {
      album = await api.updateCollection(album.id, { coverFocus: v });
      toast({ title: 'Cover focus saved', message: 'Album cards and the shared page show that part of it.' });
    } catch (err) {
      fail('Could not save the focus', err);
    }
  }

  function key(e: KeyboardEvent) {
    if (focusing && e.key === 'Escape') {
      focusing = false;
      return;
    }
    if (router.route.parts[0] === 'photo' || document.querySelector('.ov')) return;
    const t = e.target as HTMLElement;
    if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA')) return;
    if (e.key === 'i' && !e.metaKey && !e.ctrlKey && !selection.size) toggleInfo();
  }
</script>

<svelte:window onkeydown={key} />

{#snippet head()}
  {#if album}
    <div class="banner-img" class:focusing style:background-color={album.cover?.color || 'var(--bg-tertiary)'} role="presentation" onpointerdown={focusDown} onpointermove={focusMove} onpointerup={focusUp}>
      {#if cover}<img class="ph" src={cover} alt="" draggable="false" style:object-position={focusing ? focusXY[0] * 100 + '% ' + focusXY[1] * 100 + '%' : focusPos(album.cover?.focus)} />{/if}
      {#if focusing}<div class="fhint"><Icon name="photos" size={14} />Drag over the cover to choose what stays in view · Esc to stop</div>{/if}
      <div class="banner-in">
        <div class="grow" style="min-width: 0">
          <div class="crumbs" style="font-size: 12px; margin-bottom: 6px">
            <a class="t2" href="/albums">Albums</a>
            {#if album.parent}{@const p = all.find((c) => c.id === album!.parent)}{#if p}<span class="sepdot">›</span><a class="t2" href="/albums?set={p.id}">{p.name}</a>{/if}{/if}
          </div>
          <h1>
            {#if editable}<button class="edt" type="button" title="Rename" onclick={() => (edit = { kind: 'rename', text: album!.name, busy: false, error: '' })}>{album.name}</button>{:else}{album.name}{/if}
            {#if album.kind === 'smart'}<span class="pill acc">SMART</span>{/if}
          </h1>
          <p>
            {plural(album.count, 'photo')} · {album.mine ? 'yours' : album.owner.name + '’s'}{album.role ? ' · you ' + (album.role === 'viewer' ? 'can see it' : album.role === 'contributor' ? 'can add photos' : 'can edit it') : ''} · updated {shortDate(new Date(album.updated))}
            {#if album.description}<br />{album.description}{:else if editable}<br /><button class="edt t3" type="button" onclick={() => (edit = { kind: 'describe', text: '', busy: false, error: '' })}>Add a description</button>{/if}
          </p>
        </div>
        <div class="bact">
          {#if editable && feature('shares')}<button class="btn sm" type="button" onclick={() => (sharing = true)}><Icon name="share" size={14} />Share{#if album.shared}<span class="dotacc"></span>{/if}</button>{/if}
          {#if canUpload}<button class="btn sm pri" type="button" onclick={() => (ui.upload = { files: [], album })}><Icon name="upload" size={14} />Upload</button>{/if}
          <Popover align="right" width={240}>
            {#snippet button({ toggle, open })}
              <button class="btn sm" type="button" aria-haspopup="menu" aria-expanded={open} onclick={toggle}><Icon name="list" size={14} />Order</button>
            {/snippet}
            {#snippet children({ close })}
              {#each SORTS.filter(([s]) => s !== 'custom' || isAlbum) as [s, label] (s)}
                <button class="mi" type="button" onclick={() => { close(); void setSort(s); }}>{#if sort === s}<Icon name="check" />{:else}<span style="width: 14px"></span>{/if}{label}</button>
              {/each}
              {#if !editable}<div class="msep"></div><p class="hint" style="padding: 4px 10px; font-size: 11px">For you only: the album’s own order is its owner’s.</p>{/if}
            {/snippet}
          </Popover>
          {#if editable}
            <Popover align="right" width={240}>
              {#snippet button({ toggle, open })}
                <button class="btn sm" type="button" aria-label="More" aria-haspopup="menu" aria-expanded={open} onclick={toggle}><Icon name="more" size={14} /></button>
              {/snippet}
              {#snippet children({ close })}
                <button class="mi" type="button" onclick={() => { close(); edit = { kind: 'rename', text: album!.name, busy: false, error: '' }; }}><Icon name="tag" />Rename</button>
                <button class="mi" type="button" onclick={() => { close(); edit = { kind: 'describe', text: album!.description || '', busy: false, error: '' }; }}><Icon name="list" />Description</button>
                {#if album!.kind === 'smart'}<button class="mi" type="button" onclick={() => { close(); edit = { kind: 'rules', text: album!.rules || '', busy: false, error: '', count: '' }; }}><Icon name="smart" />Rules</button>{/if}
                {#if isAlbum}<button class="mi" type="button" onclick={() => { close(); edit = { kind: 'landing', text: '', busy: false, error: '', folder: null }; }}><Icon name="folder" />Landing folder</button>{/if}
                <button class="mi" type="button" onclick={() => { close(); edit = { kind: 'set', text: '', busy: false, error: '', parent: album!.parent || '' }; }}><Icon name="albums" />Move to a set</button>
                {#if album!.cover}<button class="mi" type="button" onclick={() => { close(); startFocus(); }}><Icon name="eye" />The cover’s focal point</button>{/if}
                <div class="msep"></div>
                <button class="mi danger" type="button" onclick={() => { close(); void remove(); }}><Icon name="trash" />Delete album</button>
              {/snippet}
            </Popover>
          {/if}
          <button class="btn sm hide-s" class:on={ui.info} type="button" aria-label="Info (I)" onclick={() => toggleInfo()}><Icon name="info" size={14} /></button>
        </div>
      </div>
    </div>
    {#if album.kind === 'smart' && album.rules}<p class="hint rules"><Icon name="smart" size={12} /> <span class="mono">{album.rules}</span> · each person sees only what they may read.</p>{/if}
    {#if sort === 'custom' && editable && items.length > 1}<p class="hint rules">Drag photos to reorder them; select several to move them together.</p>{/if}
  {/if}
{/snippet}

<div style="display: flex; flex: 1 1 auto; min-height: 0">
  <div style="display: flex; flex-direction: column; flex: 1 1 auto; min-width: 0">
    {#if selection.size}
      <SelectionBar {album} onremoved={(ids, undo) => (undo ? loadItems(true) : (items = items.filter((e) => !ids.includes(e.id))))} oncover={(c) => (album = c)} />
    {/if}
    {#if error && !album}
      <div class="empty"><Icon name="alert" size={20} /><div>{error}</div><a class="btn sm" href="/albums">Albums</a></div>
    {:else if !album || (loading && !items.length)}
      <div class="scroll">{@render head()}<div class="empty"><span class="spinner"></span></div></div>
    {:else if !items.length}
      <div class="scroll">
        {@render head()}
        <div class="empty">
          <div>{album.kind === 'smart' ? 'Nothing matches these rules yet.' : 'This album is empty.'}</div>
          {#if isAlbum && contributes}
            <div style="display: flex; gap: 8px; flex-wrap: wrap; justify-content: center">
              <a class="start" href="/photos" style="width: 260px"><Icon name="photos" /><div><b>Add from the timeline</b><span>Select photos, press A, tick {album.name}.</span></div></a>
              {#if canUpload}<button class="start" type="button" style="width: 260px" onclick={() => (ui.upload = { files: [], album })}><Icon name="upload" /><div><b>Upload into it</b><span>They land in its landing folder and join it.</span></div></button>{/if}
            </div>
          {/if}
        </div>
      </div>
    {:else}
      <PhotoGrid {groups} onopen={open} top={head} scrubber={false} headers={false} busy={more} onnearend={() => next && loadItems(false)} onreorder={sort === 'custom' && editable ? reorder : undefined} />
    {/if}
  </div>
  {#if ui.info}
    <InfoPanel entry={infoEntry} onclose={() => toggleInfo(false)} {album} oncaption={editable && isAlbum ? (e) => (edit = { kind: 'caption', text: e.item?.caption || '', busy: false, error: '', entry: e }) : undefined} />
  {/if}
</div>

{#if sharing && album}
  <ShareDialog target={album.id} kind={album.kind} name={album.name} onclose={() => { sharing = false; void loadAlbum(); }} />
{/if}

{#if edit}
  <Modal title={edit.kind === 'rename' ? 'Rename the album' : edit.kind === 'describe' ? 'Description' : edit.kind === 'rules' ? 'Rules of ' + album?.name : edit.kind === 'landing' ? 'Landing folder' : edit.kind === 'caption' ? 'Caption · ' + edit.entry?.name : 'Move to a set'} onclose={() => (edit = null)} width={edit.kind === 'landing' ? 520 : undefined}>
    <form style="display: contents" onsubmit={save}>
      {#if edit.kind === 'rename'}
        <div class="field"><label for="al-n">Name</label><input id="al-n" class="inp" type="text" bind:value={edit.text} maxlength="200" required /></div>
      {:else if edit.kind === 'describe' || edit.kind === 'caption'}
        <div class="field"><label for="al-d">{edit.kind === 'caption' ? 'Caption, shown under the photo in the album' : 'Description'}</label><textarea id="al-d" class="inp" rows="4" bind:value={edit.text} style="height: auto; padding: 8px 10px"></textarea></div>
      {:else if edit.kind === 'rules'}
        <div class="field"><label for="al-r">Rules</label><input id="al-r" class="inp mono" type="text" bind:value={edit.text} oninput={liveCount} spellcheck="false" /></div>
        <p class="hint" style="margin: 0; font-size: 11.5px">{edit.count || 'The search language, as in the search field.'}</p>
      {:else if edit.kind === 'landing'}
        <p class="hint" style="margin: 0">Uploads into {album?.name} go here, then join the album. Without one, each person’s go to a folder named after the album in their own upload folder.</p>
        <FolderPicker bind:value={edit.folder} start={album?.landing || null} />
      {:else}
        <div class="field"><label for="al-s">Set</label>
          <select id="al-s" class="sel-f tall" bind:value={edit.parent}>
            <option value="">None: at the top</option>
            {#each sets.filter((x) => x.id !== album?.id) as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
          </select>
        </div>
      {/if}
      {#if edit.error}<div class="note err"><Icon name="alert" /><span>{edit.error}</span></div>{/if}
      <div class="mfoot">
        {#if edit.kind === 'landing' && album?.landing}<button class="btn ghost" type="button" onclick={() => { if (edit) edit.folder = null; }} style="margin-right: auto">Use each person’s upload folder</button>{/if}
        <button class="btn" type="button" onclick={() => (edit = null)}>Cancel</button>
        <button class="btn pri" type="submit" disabled={edit.busy || (edit.kind === 'rename' && !edit.text.trim())}>Save</button>
      </div>
    </form>
  </Modal>
{/if}

<style>
  .banner-img {
    height: 220px;
    position: relative;
    overflow: hidden;
  }
  .banner-img.focusing {
    cursor: crosshair;
    box-shadow: inset 0 0 0 2px var(--accent);
  }
  .fhint {
    position: absolute;
    top: 12px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 2;
    padding: 6px 12px;
    border-radius: 6px;
    background: rgba(0, 0, 0, 0.6);
    font-size: 12px;
    display: flex;
    gap: 6px;
    align-items: center;
    pointer-events: none;
  }
  .banner-img .ph {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .banner-img::after {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(transparent 20%, rgba(17, 17, 19, 0.94));
  }
  .banner-in {
    position: absolute;
    left: 24px;
    right: 24px;
    bottom: 18px;
    z-index: 1;
    display: flex;
    align-items: flex-end;
    gap: 16px;
    flex-wrap: wrap;
  }
  h1 {
    margin: 0;
    font-size: 28px;
    font-weight: 700;
    letter-spacing: -0.02em;
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .banner-in p {
    margin: 4px 0 0;
    color: rgba(245, 245, 247, 0.75);
    font-size: 12.5px;
  }
  .bact {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .edt {
    border: 0;
    background: none;
    padding: 0;
    font: inherit;
    color: inherit;
    text-align: left;
    border-radius: 4px;
  }
  .edt:hover {
    box-shadow: 0 0 0 2px rgba(var(--accent-rgb), 0.35);
  }
  .rules {
    padding: 10px 24px 0;
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .btn.on {
    color: var(--accent);
  }
  .dotacc {
    width: 6px;
    height: 6px;
    border-radius: 3px;
    background: var(--accent);
  }
</style>

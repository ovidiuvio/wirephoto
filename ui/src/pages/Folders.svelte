<script lang="ts">
  // Folders (1.8): the library as it is on disk, for organising files. Subfolders on top, the folder's photos in
  // justified rows by name. Every action is the entry API, so its rules hold: a taken name gets the next free one,
  // deletes go to the trash and say so with an Undo.
  import PhotoGrid from '../components/PhotoGrid.svelte';
  import SelectionBar from '../components/SelectionBar.svelte';
  import InfoPanel from '../components/InfoPanel.svelte';
  import Icon from '../components/Icon.svelte';
  import Modal from '../components/Modal.svelte';
  import { api, type Entry, type Library } from '../lib/api';
  import { compact, n, plural } from '../lib/format';
  import { navigate, router } from '../lib/router.svelte';
  import { feature, libraryById, session } from '../lib/session.svelte';
  import { INCLUDE } from '../lib/organise.svelte';
  import FilterChips from '../components/FilterChips.svelte';
  import { onAnnotation, onChange, onFilled } from '../lib/changes.svelte';
  import { patchAnnotations } from '../lib/organise.svelte';
  import { KINDS } from '../lib/timeline.svelte';
  import { anchor, selection } from '../lib/selection.svelte';
  import { openViewer, toggleInfo, ui } from '../lib/ui.svelte';
  import { reveal } from '../lib/tree.svelte';
  import { trash } from '../lib/actions';
  import { fail, toast } from '../lib/toast.svelte';

  let { id }: { id: string | null } = $props();
  let sharing = $state(false);

  let folder = $state<Entry | null>(null);
  let chain = $state<Entry[]>([]);
  let subs = $state<Entry[] | null>(null);
  let photos = $state<Entry[] | null>(null);
  let others = $state(0);
  let error = $state<string | null>(null);
  let seq = 0;

  async function load(fid: string, quiet = false) {
    const my = ++seq;
    if (!quiet) {
      subs = null;
      photos = null;
      error = null;
    }
    try {
      const filt = filters();
      const filtered = Object.keys(filt).length > 0;
      const inc = feature('annotations') ? INCLUDE : undefined;
      const [f, kids, matching] = await Promise.all([
        api.entry(fid),
        api.entriesAll({ parent: fid, sort: 'name', include: inc }),
        filtered ? api.entriesAll({ parent: fid, sort: 'name', kind: KINDS, include: inc, ...filt }) : Promise.resolve(null),
      ]);
      if (my !== seq) return;
      if (f.kind !== 'folder') {
        navigate('/folders/' + encodeURIComponent(f.parent || ''), { replace: true });
        return;
      }
      folder = f;
      const live = kids.filter((e) => !e.trashed);
      subs = live.filter((e) => e.kind === 'folder');
      const all = live.filter((e) => e.kind === 'image' || e.kind === 'raw' || e.kind === 'video');
      others = live.length - subs.length - all.length;
      photos = matching ? matching.filter((e) => !e.trashed) : all;
      if (!quiet) {
        void reveal(f);
        void ancestors(f, my);
      }
    } catch (e) {
      if (my === seq) error = (e as Error).message;
    }
  }

  async function ancestors(f: Entry, my: number) {
    const out: Entry[] = [];
    let cur: Entry = f;
    for (let i = 0; cur.parent && i < 64; i++) {
      try {
        cur = await api.entry(cur.parent);
      } catch {
        break;
      }
      out.unshift(cur);
    }
    if (my === seq) chain = out;
  }

  // Filters (6.3) as on the timeline, from the URL.
  const filterKey = $derived(['rating', 'flag', 'label', 'favourite', 'keyword'].map((k) => router.page.query.get(k) || '').join('|'));
  function filters(): Record<string, string> {
    const q = new URLSearchParams(location.search);
    return Object.fromEntries(['rating', 'flag', 'label', 'favourite', 'keyword'].filter((k) => q.get(k)).map((k) => [k, q.get(k)!]));
  }

  $effect(() => {
    void filterKey;
    if (id) void load(id);
    else {
      folder = null;
      chain = [];
    }
  });

  const lib = $derived<Library | undefined>(folder ? libraryById(folder.library) : undefined);
  const readOnly = $derived(!lib || lib.readOnly || lib.access === 'read');
  const why = $derived(!lib ? '' : lib.readOnly ? lib.name + ' is read-only' : lib.access === 'read' ? 'You may read ' + lib.name + ', not change it' : '');
  const isRoot = $derived(!!folder && !folder.parent);

  // Uploads from here land in this folder (1.9).
  $effect(() => {
    ui.uploadFolder = folder && !readOnly ? folder.id : null;
    return () => (ui.uploadFolder = null);
  });

  $effect(() => {
    ui.scope = {
      name: folder ? (lib?.name || '') + (folder.path === '/' ? '' : folder.path.replace(/\//g, ' › ')) : 'Folders',
      count: photos ? plural(photos.length, 'photo') + (subs?.length ? ' · ' + plural(subs.length, 'folder') : '') : '',
    };
  });

  // Live: what changes in this folder shows at once.
  let again = 0;
  function soon() {
    clearTimeout(again);
    again = window.setTimeout(() => folder && load(folder.id, true), 250);
  }
  $effect(() => {
    const a = onChange((c) => {
      if (folder && (c.entry.parent === folder.id || c.entry.id === folder.id)) soon();
    });
    const b = onFilled((parents) => {
      if (folder && parents.includes(folder.id)) soon();
    });
    const c = onAnnotation((x) => photos && patchAnnotations(photos, x));
    return () => {
      c();
      a();
      b();
    };
  });

  const groups = $derived(
    photos && photos.length ? [{ key: 'f:' + (folder?.id || ''), label: plural(photos.length, 'photo'), count: photos.length, aspect: 1.5, items: photos }] : [],
  );

  function open(e: Entry, order: Entry[]) {
    navigate(openViewer(order, e, location.pathname, folder?.name || 'Folder'));
  }

  // ---- folder actions ----
  let dialog = $state<null | { kind: 'new' | 'rename'; target?: Entry; name: string; busy: boolean; error: string }>(null);

  async function submitDialog(e: Event) {
    e.preventDefault();
    if (!dialog || !folder) return;
    const name = dialog.name.trim();
    if (!name) return;
    dialog.busy = true;
    dialog.error = '';
    try {
      if (dialog.kind === 'new') {
        const made = await api.createFolder(folder.id, name);
        toast({ title: 'Made “' + made.name + '”', message: made.name !== name ? '“' + name + '” was taken: it got the next free name.' : 'In ' + folder.name + '.', action: { label: 'Open', run: () => navigate('/folders/' + made.id) } });
      } else if (dialog.target) {
        const before = dialog.target;
        const done = await api.rename(before.id, name);
        toast({
          title: 'Renamed to “' + done.name + '”',
          message: done.name !== name ? '“' + name + '” was taken: it got the next free name.' : 'Was “' + before.name + '”.',
          action: { label: 'Undo', run: async () => { await api.rename(before.id, before.name).catch((x) => fail('Could not undo', x)); void load(folder!.id, true); } },
        });
      }
      dialog = null;
      void load(folder.id, true);
    } catch (err) {
      if (dialog) {
        dialog.busy = false;
        dialog.error = (err as Error).message;
      }
    }
  }

  async function trashFolder(f: Entry) {
    const parent = f.parent;
    await trash([f], (gone) => {
      if (gone.has(f.id) && folder?.id === f.id && parent) navigate('/folders/' + parent, { replace: true });
      else if (folder) void load(folder.id, true);
    });
  }

  const infoEntry = $derived(anchor.id ? selection.get(anchor.id) || null : null);
</script>

{#snippet tiles()}
  {#if subs && subs.length}
    <div class="ftiles">
      {#each subs as s (s.id)}
        <div class="ftile">
          <a href="/folders/{s.id}" class="fopen">
            <span class="fi"><Icon name="folder" size={20} duo /></span>
            <span class="grow"><b class="ell">{s.name}</b><span class="ell">{s.counts ? [s.counts.folders ? plural(s.counts.folders, 'folder') : '', s.counts.files ? compact(s.counts.files) + (s.counts.files === 1 ? ' file' : ' files') : ''].filter(Boolean).join(' · ') || 'Empty' : ''}</span></span>
          </a>
          {#if !readOnly}
            <span class="facts">
              <button class="ibtn" type="button" aria-label="Rename {s.name}" title="Rename" onclick={() => (dialog = { kind: 'rename', target: s, name: s.name, busy: false, error: '' })}><Icon name="tag" size={14} /></button>
              <button class="ibtn" type="button" aria-label="Move {s.name} to the trash" title="Move to trash" onclick={() => trashFolder(s)}><Icon name="trash" size={14} /></button>
            </span>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
  {#if others}<p class="hint" style="padding: 0 16px 4px">{plural(others, 'other file')} here (not photos or videos), listed in apps that read files.</p>{/if}
{/snippet}

<div style="display: flex; flex: 1 1 auto; min-height: 0">
  <div style="display: flex; flex-direction: column; flex: 1 1 auto; min-width: 0">
    {#if selection.size}
      <SelectionBar onmoved={() => folder && load(folder.id, true)} ongone={() => folder && load(folder.id, true)} onundo={() => folder && load(folder.id, true)} />
    {:else}
      <div class="bar">
        {#if folder}
          <div class="crumbs grow" style="overflow: hidden">
            {#each chain as c (c.id)}
              <a class="t2 ell" style="font-size: 12px; flex: 0 1 auto; min-width: 24px; max-width: 160px" href="/folders/{c.id}">{c.parent ? c.name : lib?.name || c.name}</a><span class="sepdot">›</span>
            {/each}
            <span class="ttl ell" style="min-width: 48px">{isRoot ? lib?.name : folder.name}</span>
            {#if readOnly}<span class="pill" title={why}>READ-ONLY</span>{/if}
          </div>
          {#if feature('shares')}<button class="ibtn hide-s" type="button" disabled={readOnly} aria-label="Share a link to this folder" title={why || 'Share a link'} onclick={() => (sharing = true)}><Icon name="share" /></button>{/if}
          <button class="ibtn hide-s" type="button" disabled={readOnly} aria-label="New folder" title={why || 'New folder'} onclick={() => (dialog = { kind: 'new', name: '', busy: false, error: '' })}><Icon name="folderPlus" /></button>
          <button class="btn sm ghost" type="button" disabled={readOnly} title={why || 'Upload into this folder'} onclick={() => (ui.upload = { files: [], folder: folder?.id })}><Icon name="upload" size={14} /><span class="hide-s">Upload here</span></button>
          {#if !isRoot}
            <button class="ibtn hide-s" type="button" disabled={readOnly} aria-label="Rename this folder" title={why || 'Rename (F2)'} onclick={() => (dialog = { kind: 'rename', target: folder!, name: folder!.name, busy: false, error: '' })}><Icon name="tag" /></button>
            <button class="ibtn hide-s" type="button" disabled={readOnly} aria-label="Move this folder to the trash" title={why || 'Move to trash'} onclick={() => trashFolder(folder!)}><Icon name="trash" /></button>
          {/if}
          <FilterChips />
          <button class="ibtn hide-s" class:on={ui.info} type="button" aria-label="Info panel (I)" onclick={() => toggleInfo()}><Icon name="info" /></button>
        {:else}
          <span class="ttl">Folders</span>
        {/if}
      </div>
    {/if}

    {#if !id}
      <div class="scroll">
        <div class="ftiles" style="padding-top: 16px">
          {#each session.libraries as l (l.id)}
            <div class="ftile">
              <a class="fopen" href="/folders/{l.root}">
                <span class="fi"><Icon name="server" size={20} /></span>
                <span class="grow"><b class="ell">{l.name}</b><span class="ell">{l.offline ? 'Offline' : l.readOnly ? 'Read-only' : l.access === 'read' ? 'You may read it' : 'You may read and write'}{l.owner ? ' · ' + l.owner.name + '’s' : ''}</span></span>
              </a>
            </div>
          {/each}
        </div>
      </div>
    {:else if error}
      <div class="empty"><Icon name="alert" size={20} /><div>{error}</div></div>
    {:else if !subs || !photos}
      <div class="empty"><span class="spinner"></span></div>
    {:else if !subs.length && !photos.length}
      <div class="empty">
        <div>{others ? plural(others, 'file') + ' here, none of them photos or videos.' : 'This folder is empty.'}</div>
        {#if !readOnly}
          <button class="start" type="button" onclick={() => (ui.upload = { files: [], folder: folder?.id })}><Icon name="upload" /><div><b>Upload into {folder?.name || 'this folder'}</b><span>Or drop files or a folder anywhere on this page.</span></div></button>
        {/if}
      </div>
    {:else if !photos.length}
      <div class="scroll" style="padding-top: 12px">{@render tiles()}</div>
    {:else}
      <PhotoGrid {groups} onopen={open} top={tiles} scrubber={false} />
    {/if}
  </div>
  {#if ui.info && id}
    <InfoPanel entry={infoEntry} onclose={() => toggleInfo(false)} empty={folder ? (folder.counts ? n(folder.counts.files) + ' files and ' + n(folder.counts.folders) + ' folders in ' + folder.name + '. Select a photo to see its facts.' : '') : ''} />
  {/if}
</div>

{#if sharing && folder}
  {#await import('../components/ShareDialog.svelte') then m}
    <m.default target={folder.id} kind="folder" name={folder.parent ? folder.name : lib?.name || folder.name} onclose={() => (sharing = false)} />
  {/await}
{/if}

{#if dialog}
  <Modal title={dialog.kind === 'new' ? 'New folder in ' + (folder?.name || '') : 'Rename “' + (dialog.target?.name || '') + '”'} onclose={() => (dialog = null)}>
    <form style="display: contents" onsubmit={submitDialog}>
      <div class="field"><label for="fd-name">Name</label><input id="fd-name" class="inp" type="text" bind:value={dialog.name} autocomplete="off" /></div>
      <p class="hint" style="margin: 0">{dialog.kind === 'new' ? 'A taken name gets the next free one.' : 'Apps that know it by its ID keep finding it; a taken name gets the next free one.'}</p>
      {#if dialog.error}<div class="note err"><Icon name="alert" /><span>{dialog.error}</span></div>{/if}
      <div class="mfoot">
        <button class="btn" type="button" onclick={() => (dialog = null)}>Cancel</button>
        <button class="btn pri" type="submit" disabled={dialog.busy || !dialog.name.trim()}>{dialog.kind === 'new' ? 'Make folder' : 'Rename'}</button>
      </div>
    </form>
  </Modal>
{/if}

<style>
  .ftiles {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 8px;
    padding: 0 16px 12px;
  }
  .ftile {
    position: relative;
    border-radius: 8px;
    background: var(--band);
    border: 1px solid transparent;
    transition: background var(--fast), border-color var(--fast);
  }
  .ftile:hover {
    background: rgba(255, 255, 255, 0.06);
    border-color: var(--border);
  }
  .fopen {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    min-width: 0;
  }
  .fi {
    color: var(--text-2);
    display: flex;
  }
  .fopen b {
    display: block;
    font-size: 12.5px;
    font-weight: 500;
  }
  .fopen span.ell {
    display: block;
    font-size: 11px;
    color: var(--text-3);
    margin-top: 1px;
  }
  .facts {
    position: absolute;
    right: 6px;
    top: 50%;
    transform: translateY(-50%);
    display: flex;
    gap: 2px;
    opacity: 0;
    transition: opacity var(--fast);
    background: var(--bg-secondary);
    border-radius: 6px;
  }
  .ftile:hover .facts,
  .ftile:focus-within .facts {
    opacity: 1;
  }
</style>

<script lang="ts">
  // The upload dialog (1.9): what goes up and where, decided before the first byte. From the toolbar or the
  // timeline it lands in the person's own library, Uploads/<date> (POST /v1/uploads/target says where once the
  // server has it); from a folder, in that folder; or any folder they may write.
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import { api, isMissing, type Entry, type Library } from '../lib/api';
  import { bytes, isoDay, plural } from '../lib/format';
  import { feature, isMine, libraryById, writable } from '../lib/session.svelte';
  import { fail, toast } from '../lib/toast.svelte';
  import { ui } from '../lib/ui.svelte';
  import { readDrop, readPicked, type Picked } from '../lib/upload/files';
  import { upload, type Dest } from '../lib/transfers.svelte';

  let picked = $state<Picked[]>(ui.upload?.files || []);
  const startFolder = ui.upload?.folder || null;

  const album = ui.upload?.album || null;
  let target = $state<'default' | 'here' | 'other' | 'album' | 'newalbum'>(album ? 'album' : startFolder ? 'here' : 'default');
  // Into an album: its landing folder, or a folder named after it in the uploader's own (POST /v1/uploads/target).
  let albumDest = $state<Dest | null>(null);
  let albumError = $state('');
  if (album) {
    api.uploadTarget({ collection: album.id }).then(
      (t) => (albumDest = { folder: t.folder, library: t.library, collection: album.id, where: album.name + ' (' + (libraryById(t.library)?.name || t.library) + (t.path === '/' ? '' : t.path.replace(/\//g, ' › ')) + ')' }),
      (e) => (albumError = (e as Error).message),
    );
  }
  let fallback = $state<Dest | null>(null);
  let here = $state<{ entry: Entry; lib: Library } | null>(null);
  let busy = $state(false);

  const libs = writable();
  const today = isoDay(new Date());

  // The default target: the server's answer, else the first library this person may write (their own first).
  $effect(() => {
    api.uploadTarget({}).then(
      (t) => (fallback = { folder: t.folder, library: t.library, where: (libraryById(t.library)?.name || t.library) + (t.path === '/' ? '' : t.path.replace(/\//g, ' › ')) }),
      (e) => {
        const lib = libs.find(isMine) || libs[0];
        if (!lib) return;
        if (!isMissing(e)) console.warn('upload target', e);
        fallback = { folder: null, library: lib.id, where: lib.name + ' › Uploads › ' + today, makePath: ['Uploads', today] };
      },
    );
  });

  $effect(() => {
    if (!startFolder) return;
    api.entry(startFolder).then((entry) => {
      const lib = libraryById(entry.library);
      if (lib) here = { entry, lib };
    });
  });

  // "A folder…": browse the libraries this person may write.
  let browseLib = $state<string>(libs[0]?.id || '');
  let browseAt = $state<Entry | null>(null);
  let browseKids = $state<Entry[] | null>(null);
  let browseTrail = $state<Entry[]>([]);

  async function browse(id: string, trail: Entry[]) {
    browseKids = null;
    try {
      const [e, kids] = await Promise.all([api.entry(id), api.entriesAll({ parent: id, kind: 'folder', sort: 'name' })]);
      browseAt = e;
      browseTrail = trail;
      browseKids = kids.filter((k) => !k.trashed);
    } catch (err) {
      fail('Could not read the folder', err);
      browseKids = [];
    }
  }

  $effect(() => {
    if (target !== 'other') return;
    const l = libraryById(browseLib);
    if (l && (!browseAt || browseAt.library !== l.id)) void browse(l.root, []);
  });

  const dest = $derived.by<Dest | null>(() => {
    if (target === 'here' && here) return { folder: here.entry.id, library: here.lib.id, where: here.lib.name + (here.entry.path === '/' ? '' : here.entry.path.replace(/\//g, ' › ')) };
    if (target === 'other' && browseAt) {
      const l = libraryById(browseAt.library);
      return { folder: browseAt.id, library: browseAt.library, where: (l?.name || '') + (browseAt.path === '/' ? '' : browseAt.path.replace(/\//g, ' › ')) };
    }
    if (target === 'default') return fallback;
    if (target === 'album') return albumDest;
    // A new album: made when the upload starts (its landing folder is decided then).
    if (target === 'newalbum' && newAlbum.trim()) return { folder: null, library: null, where: 'the new album ' + newAlbum.trim() };
    return null;
  });

  const total = $derived(picked.reduce((s, p) => s + p.file.size, 0));
  const folders = $derived(new Set(picked.map((p) => p.rel.split('/').slice(0, -1).join('/')).filter(Boolean)).size);
  const what = $derived(picked.length === 1 ? picked[0].rel : plural(picked.length, 'file'));

  let filesInput: HTMLInputElement | undefined = $state();
  let dirInput: HTMLInputElement | undefined = $state();
  let over = $state(false);

  function add(more: Picked[]) {
    const seen = new Set(picked.map((p) => p.rel + '|' + p.file.size));
    picked = [...picked, ...more.filter((p) => !seen.has(p.rel + '|' + p.file.size))];
  }

  async function dropped(e: DragEvent) {
    e.preventDefault();
    e.stopPropagation();
    over = false;
    if (e.dataTransfer) add(await readDrop(e.dataTransfer));
  }

  function close() {
    ui.upload = null;
  }

  let newAlbum = $state('');

  async function start() {
    if (!dest || !picked.length) return;
    busy = true;
    try {
      let d = $state.snapshot(dest) as Dest;
      if (target === 'newalbum') {
        const c = await api.createCollection({ kind: 'album', name: newAlbum.trim() });
        try {
          const t = await api.uploadTarget({ collection: c.id });
          d = { folder: t.folder, library: t.library, collection: c.id, where: c.name };
        } catch (e) {
          await api.trashCollection(c.id).catch(() => {});
          throw e;
        }
      }
      const job = await upload(picked, d);
      toast({ kind: 'info', title: 'Uploading ' + what, message: 'To ' + job.where + ' · they appear as each one finishes.', action: { label: 'Show', run: () => { ui.drawer = true; } } });
      close();
    } catch (e) {
      fail('Could not start the upload', e);
      busy = false;
    }
  }
</script>

<Modal onclose={close} width={760} icon="upload" asideTitle="Upload" label="Upload photos">
  {#snippet aside()}
    <p>Resumable: a dropped connection picks up where it stopped, and uploading the same files again later sends only what is missing.</p>
    <p>Photos your libraries already hold are copied on the server, not sent again; ones the folder has are skipped.</p>
  {/snippet}
  <div class="head">
    <h2 class="ell">{picked.length ? what + ' · ' + bytes(total) : 'Upload photos'}</h2>
    <button class="mclose" type="button" aria-label="Close" onclick={close}><Icon name="x" size={14} /></button>
  </div>
  <div
    class="start"
    class:drop={over}
    role="button"
    tabindex="0"
    style="justify-content: center; padding: 18px; cursor: pointer"
    onclick={() => filesInput?.click()}
    onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); filesInput?.click(); } }}
    ondragover={(e) => { e.preventDefault(); e.stopPropagation(); over = true; }}
    ondragleave={() => (over = false)}
    ondrop={dropped}
  >
    <Icon name="upload" class="t2" />
    <div>
      <b>{picked.length ? 'Drop more photos or a folder here' : 'Drop photos or a folder here'}</b>
      <span>Or <button class="linkish" type="button" onclick={(e) => { e.stopPropagation(); filesInput?.click(); }}>choose files</button> · <button class="linkish" type="button" onclick={(e) => { e.stopPropagation(); dirInput?.click(); }}>choose a folder</button> · from the camera roll on a phone</span>
    </div>
  </div>
  <input bind:this={filesInput} type="file" multiple hidden onchange={(e) => { add(readPicked((e.currentTarget as HTMLInputElement).files)); (e.currentTarget as HTMLInputElement).value = ''; }} />
  <input bind:this={dirInput} type="file" multiple hidden webkitdirectory onchange={(e) => { add(readPicked((e.currentTarget as HTMLInputElement).files)); (e.currentTarget as HTMLInputElement).value = ''; }} />
  {#if picked.length > 1 || folders}
    <p class="hint" style="margin: -6px 0 0; font-size: 11px">{plural(picked.length, 'file')}{folders ? ' in ' + plural(folders, 'folder') + ', kept as they are' : ''}. <button class="linkish" type="button" onclick={() => (picked = [])}>Clear</button></p>
  {/if}

  <span class="flabel">Where they go</span>
  <div style="display: flex; flex-direction: column; gap: 4px">
    {#if album}
      <button class="preset" class:on={target === 'album'} type="button" disabled={!!albumError} onclick={() => (target = 'album')}>
        <span class="pt"><Icon name="albums" /></span><b>The album: {album.name}</b><span class="sub">{albumError || (albumDest ? 'Into ' + albumDest.where.replace(album.name + ' ', '') + ', then added to the album' : 'Into its landing folder, then added to the album')}</span>
      </button>
    {/if}
    {#if startFolder}
      <button class="preset" class:on={target === 'here'} type="button" onclick={() => (target = 'here')}>
        <span class="pt"><Icon name="folder" /></span><b>{here ? here.lib.name + (here.entry.path === '/' ? '' : here.entry.path.replace(/\//g, ' › ')) : 'This folder'}</b><span class="sub">The folder you are in; a dropped folder keeps its subfolders</span>
      </button>
    {/if}
    <button class="preset" class:on={target === 'default'} type="button" disabled={!fallback} onclick={() => (target = 'default')}>
      <span class="pt"><Icon name={fallback && libraryById(fallback.library || '') && isMine(libraryById(fallback.library || '')!) ? 'lock' : 'calendar'} /></span>
      <b>{fallback ? fallback.where : 'Your uploads folder'}</b><span class="sub">{fallback?.folder ? 'Where your uploads go' : 'Today’s folder under Uploads, made if needed'}</span>
    </button>
    <button class="preset" class:on={target === 'other'} type="button" onclick={() => (target = 'other')}>
      <span class="pt"><Icon name="folder" /></span><b>A folder…</b><span class="sub">Any folder in a library you may write</span>
    </button>
    {#if feature('collections')}
      <button class="preset" class:on={target === 'newalbum'} type="button" onclick={() => (target = 'newalbum')}>
        <span class="pt"><Icon name="plus" /></span><b>New album…</b><span class="sub">Made now and filled as the photos arrive, in a folder named after it in your uploads</span>
      </button>
    {/if}
  </div>
  {#if target === 'newalbum'}
    <div class="field"><label for="up-na">Album name</label><input id="up-na" class="inp" type="text" maxlength="200" bind:value={newAlbum} placeholder="Lisbon, October 2026" /></div>
  {/if}
  {#if target === 'other'}
    <div class="picker">
      <div style="display: flex; gap: 8px; align-items: center">
        <select class="sel-f" bind:value={browseLib} aria-label="Library" onchange={() => (browseAt = null)}>
          {#each libs as l (l.id)}<option value={l.id}>{l.name}</option>{/each}
        </select>
        <div class="crumbs grow" style="font-size: 12px; overflow: hidden">
          {#each browseTrail as c, k (c.id)}
            <button class="linkish" type="button" onclick={() => browse(c.id, browseTrail.slice(0, k))}>{c.parent ? c.name : libraryById(c.library)?.name}</button><span class="sepdot">›</span>
          {/each}
          {#if browseAt}<b class="ell">{browseAt.parent ? browseAt.name : libraryById(browseAt.library)?.name}</b>{/if}
        </div>
      </div>
      <div class="pick">
        {#if browseKids === null}
          <div class="row"><span class="spinner"></span></div>
        {:else if !browseKids.length}
          <div class="row t3">No folders in here: the files go into this one.</div>
        {:else}
          {#each browseKids as k (k.id)}
            <button class="row" type="button" onclick={() => browse(k.id, [...browseTrail, browseAt!])}><Icon name="folder" /><span class="ell">{k.name}</span><span class="cnt"><Icon name="chevR" size={12} /></span></button>
          {/each}
        {/if}
      </div>
    </div>
  {/if}
  {#if dest}<p class="hint" style="margin: 0; font-size: 11.5px">Uploading to <b class="t1" style="font-weight: 500">{dest.where}</b>. Nothing there is overwritten: a taken name gets the next free one.</p>{/if}
  <div class="mfoot">
    <button class="btn" type="button" onclick={close}>Cancel</button>
    <button class="btn pri" type="button" disabled={!dest || !picked.length || busy} onclick={start}>{picked.length ? 'Upload ' + (picked.length === 1 ? '1 file' : plural(picked.length, 'file')) : 'Upload'}</button>
  </div>
</Modal>

<style>
  .linkish {
    border: 0;
    background: none;
    padding: 0;
    color: var(--accent-hover);
    font-size: inherit;
    font-weight: 500;
  }
  .linkish:hover {
    text-decoration: underline;
  }
  .picker {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .pick {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 200px;
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 4px;
  }
  .pick .row {
    width: auto;
  }
</style>

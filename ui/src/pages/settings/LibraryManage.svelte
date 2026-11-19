<script lang="ts">
  // Managing one library (1.12.1): who sees it (everyone · read or write, some people, private), its settings
  // (name, days in the trash, read-only, quota), detaching it; or adding a new one from a folder the server can see.
  import { untrack } from 'svelte';
  import Icon from '../../components/Icon.svelte';
  import Modal from '../../components/Modal.svelte';
  import UsageBar from '../../components/UsageBar.svelte';
  import { api, type AdminLibrary, type AdminUser, type Library, type LibraryAccess } from '../../lib/api';
  import { bytes, n, parseSize } from '../../lib/format';
  import { status, watchStatus } from '../../lib/status.svelte';
  import { isAdmin, refreshLibraries, session } from '../../lib/session.svelte';
  import { fail, toast } from '../../lib/toast.svelte';

  let { lib = null, onclose, onchanged }: { lib?: (Library & Partial<AdminLibrary>) | null; onclose: () => void; onchanged: () => void } = $props();

  // The form starts from the library as it was when opened.
  const lib0 = untrack(() => lib);
  const adding = !lib0;
  let tab = $state<'access' | 'storage' | 'health' | 'settings' | 'detach'>('access');
  let users = $state<AdminUser[]>([]);
  if (isAdmin()) api.users().then((r) => (users = r.items), () => {});

  // ---- access ----
  let access = $state<LibraryAccess | null>(null);
  let accessError = $state('');
  let busy = $state(false);
  if (lib0) api.access(lib0.id).then((a) => (access = a), (e) => (accessError = (e as Error).message));

  async function saveAccess() {
    if (!access || !lib) return;
    busy = true;
    try {
      access = await api.putAccess(lib.id, {
        visibility: access.visibility,
        everyoneAccess: access.everyoneAccess,
        people: access.people.map((p) => ({ id: p.id, access: p.access })),
        ...(isAdmin() && access.owner?.id ? { owner: access.owner.id } : {}),
      });
      toast({ title: lib.name + ': ' + (access.visibility === 'everyone' ? 'everyone sees it' : access.visibility === 'private' ? 'private' : 'shared with ' + access.people.length + (access.people.length === 1 ? ' person' : ' people')) });
      await refreshLibraries();
      onchanged();
    } catch (e) {
      accessError = (e as Error).message;
    } finally {
      busy = false;
    }
  }

  let addWho = $state('');
  function addPerson() {
    if (!access || !addWho) return;
    const u = users.find((x) => x.id === addWho);
    if (u && !access.people.some((p) => p.id === u.id)) access.people = [...access.people, { id: u.id, name: u.display, access: 'read' }];
    addWho = '';
  }

  // ---- settings ----
  let name = $state(lib0?.name || '');
  let trashDays = $state(String(lib0?.trashDays ?? 30));
  let readOnly = $state(!!lib0?.readOnly);
  let quota = $state(lib0?.usage?.quota ? bytes(lib0.usage.quota) : '');
  let setError = $state('');
  async function saveSettings(e: Event) {
    e.preventDefault();
    if (!lib) return;
    busy = true;
    setError = '';
    try {
      const q = quota.trim() ? parseSize(quota) : null;
      if (quota.trim() && q === null) throw new Error('A quota is a size, like 2 TB, or empty for none.');
      await api.updateLibrary(lib.id, { name: name.trim(), trashDays: Math.max(0, parseInt(trashDays, 10) || 0), readOnly, quota: q });
      await refreshLibraries();
      onchanged();
      toast({ title: 'Saved ' + name.trim() });
      onclose();
    } catch (err) {
      setError = (err as Error).message;
    } finally {
      busy = false;
    }
  }

  async function detach() {
    if (!lib) return;
    busy = true;
    try {
      await api.detachLibrary(lib.id);
      await refreshLibraries();
      onchanged();
      toast({ title: 'Detached ' + lib.name, message: 'wirephoto no longer serves it; its files are untouched, and adding the folder again brings it back.' });
      onclose();
    } catch (e) {
      fail('Could not detach ' + lib.name, e);
      busy = false;
    }
  }

  // ---- storage and health ----
  let storage = $state<Awaited<ReturnType<typeof api.libraryStorage>> | null>(null);
  let storageError = $state('');
  $effect(() => {
    if (tab === 'storage' && lib0 && !storage) api.libraryStorage(lib0.id).then((s) => (storage = s), (e) => (storageError = (e as Error).message));
    if (tab === 'health') return watchStatus();
  });
  const KIND_NAMES: Record<string, string> = { image: 'Photos', raw: 'RAW', video: 'Videos', other: 'Other files', folder: 'Folders' };
  const health = $derived(lib0 ? status.server?.libraries.find((l) => l.id === lib0.id) || null : null);
  const problems = $derived(lib0 ? (status.server?.problems || []).filter((p) => p.message.includes(lib0.id) || p.message.includes(lib0.name)) : []);
  async function rescan() {
    if (!lib0) return;
    busy = true;
    try {
      await api.rescan(lib0.id);
      toast({ title: 'Rescanning ' + lib0.name, message: 'Its folders are read again; Overview shows how far it is.' });
    } catch (e) {
      fail('Could not rescan', e);
    } finally {
      busy = false;
    }
  }

  // ---- adding: the folders the server can see ----
  let path = $state('');
  let listing = $state<{ mounts?: { path: string; readOnly: boolean; free?: number; total?: number }[]; folders?: { name: string; path: string }[]; free?: number; total?: number; readOnly?: boolean } | null>(null);
  let newId = $state('');
  let newName = $state('');
  let newVis = $state('everyone');
  let newOwner = $state('');
  let newRO = $state(false);
  let addError = $state('');
  async function browse(p: string) {
    listing = null;
    try {
      listing = await api.serverFolders(p || undefined);
      path = p;
      if (p) {
        const base = p.split('/').filter(Boolean).pop() || '';
        if (!newName || newName === slugName) newName = base.charAt(0).toUpperCase() + base.slice(1);
        if (!newId || newId === slugId) newId = base.toLowerCase().replace(/[^a-z0-9_-]+/g, '-').replace(/^-+|-+$/g, '');
        slugName = newName;
        slugId = newId;
        newRO = !!listing.readOnly;
      }
    } catch (e) {
      addError = (e as Error).message;
      listing = { folders: [] };
    }
  }
  let slugName = '';
  let typed = $state('');
  let slugId = '';
  if (adding) void browse('');
  const up = $derived(path && path !== '/' ? path.replace(/\/[^/]+\/?$/, '') || '/' : '');

  async function add(e: Event) {
    e.preventDefault();
    busy = true;
    addError = '';
    try {
      const l = await api.addLibrary({ id: newId.trim(), name: newName.trim(), path, readOnly: newRO, visibility: newVis, ...(newOwner ? { owner: newOwner } : {}) });
      await refreshLibraries();
      onchanged();
      toast({ title: 'Added ' + l.name, message: 'It is being read now; photos appear as they are found.' });
      onclose();
    } catch (err) {
      addError = (err as Error).message;
      busy = false;
    }
  }
</script>

{#if adding}
  <Modal onclose={onclose} width={760} icon="server" asideTitle="Add a library" label="Add a library">
    {#snippet aside()}
      <p>A library is a folder wirephoto serves. Its files stay where they are; wirephoto never moves or renames anything on its own.</p>
      <p>Only folders the container can see are here: mount more in docker-compose.yml.</p>
    {/snippet}
    <form style="display: contents" onsubmit={add}>
      <div class="head"><h2>Add a library</h2><button class="mclose" type="button" aria-label="Close" onclick={onclose}><Icon name="x" size={14} /></button></div>
      <div class="crumbs" style="font-size: 12px; min-width: 0">
        <button class="linkish" type="button" onclick={() => browse('')}>Mounted folders</button>
        {#if path}<span class="sepdot">›</span><span class="mono ell">{path}</span>{/if}
        {#if listing?.total}<span class="t3 num" style="margin-left: auto; white-space: nowrap">{bytes(listing.free || 0)} free of {bytes(listing.total)}</span>{/if}
      </div>
      <div style="display: flex; gap: 8px">
        <input class="inp mono grow" type="text" placeholder="Or type a path: /volume1/photos" aria-label="Folder path" bind:value={typed} onkeydown={(e) => { if (e.key === 'Enter') { e.preventDefault(); void browse(typed.trim()); } }} />
        <button class="btn sm" type="button" disabled={!typed.trim()} onclick={() => browse(typed.trim())}>Go</button>
      </div>
      <div class="pick">
        {#if listing === null}
          <div class="row"><span class="spinner"></span></div>
        {:else if listing.mounts}
          {#each listing.mounts as m (m.path)}
            <button class="row" type="button" onclick={() => browse(m.path)}><Icon name="disk" /><span class="mono ell">{m.path}</span>{#if m.readOnly}<span class="pill">READ-ONLY</span>{/if}<span class="cnt">{m.total ? bytes(m.free || 0) + ' free' : ''}</span></button>
          {/each}
        {:else}
          {#if up}<button class="row" type="button" onclick={() => browse(up)}><Icon name="chevL" /><span>Up</span></button>{/if}
          {#each listing.folders || [] as f (f.path)}
            <button class="row" type="button" onclick={() => browse(f.path)}><Icon name="folder" /><span class="ell">{f.name}</span><span class="cnt"><Icon name="chevR" size={12} /></span></button>
          {/each}
          {#if !listing.folders?.length}<div class="row t3">No folders in here: this one is chosen.</div>{/if}
        {/if}
      </div>
      <div class="two">
        <div class="field"><label for="nl-n">Name</label><input id="nl-n" class="inp" type="text" bind:value={newName} required /></div>
        <div class="field"><label for="nl-i">ID <span class="t3" style="font-weight: 400">(lib_{newId || '…'}; fixed once made: apps keep it)</span></label><input id="nl-i" class="inp mono" type="text" bind:value={newId} required /></div>
        <div class="field"><label for="nl-v">Who sees it</label><select id="nl-v" class="sel-f tall" bind:value={newVis}><option value="everyone">Everyone</option><option value="people">Some people (chosen next)</option><option value="private">Only its owner</option></select></div>
        <div class="field"><label for="nl-o">Owner</label><select id="nl-o" class="sel-f tall" bind:value={newOwner}><option value="">The server’s owner</option>{#each users.filter((u) => u.role !== 'owner') as u (u.id)}<option value={u.id}>{u.display}</option>{/each}</select></div>
      </div>
      <label class="check"><button class="tog" class:on={newRO} type="button" role="switch" aria-checked={newRO} aria-label="Read-only" onclick={() => (newRO = !newRO)}></button>Read-only: apps can read but not upload, rename, move or delete</label>
      {#if addError}<div class="note err"><Icon name="alert" /><span>{addError}</span></div>{/if}
      <div class="mfoot"><button class="btn" type="button" onclick={onclose}>Cancel</button><button class="btn pri" type="submit" disabled={busy || !path || !newName.trim() || !newId.trim()}>Add {path ? path.split('/').filter(Boolean).pop() : 'library'}</button></div>
    </form>
  </Modal>
{:else if lib}
  <Modal title={lib.name} onclose={onclose} width={560}>
    <div class="ltabs" role="tablist">
      <button class:on={tab === 'access'} type="button" role="tab" aria-selected={tab === 'access'} onclick={() => (tab = 'access')}>Who sees it</button>
      {#if isAdmin()}
        <button class:on={tab === 'storage'} type="button" role="tab" aria-selected={tab === 'storage'} onclick={() => (tab = 'storage')}>Storage</button>
        <button class:on={tab === 'health'} type="button" role="tab" aria-selected={tab === 'health'} onclick={() => (tab = 'health')}>Health</button>
        <button class:on={tab === 'settings'} type="button" role="tab" aria-selected={tab === 'settings'} onclick={() => (tab = 'settings')}>Settings</button>
        <button class:on={tab === 'detach'} type="button" role="tab" aria-selected={tab === 'detach'} onclick={() => (tab = 'detach')}>Detach</button>
      {/if}
    </div>
    {#if tab === 'access'}
      {#if accessError}<div class="note err"><Icon name="alert" /><span>{accessError}</span></div>{/if}
      {#if !access}
        <span class="spinner"></span>
      {:else}
        <div class="seg" role="group" aria-label="Who sees it">
          <button class:on={access.visibility === 'everyone'} type="button" onclick={() => (access!.visibility = 'everyone')}>Everyone</button>
          <button class:on={access.visibility === 'people'} type="button" onclick={() => (access!.visibility = 'people')}>Some people</button>
          <button class:on={access.visibility === 'private'} type="button" onclick={() => (access!.visibility = 'private')}>Only {access.owner?.id === session.user?.id ? 'me' : access.owner?.name || 'its owner'}</button>
        </div>
        {#if access.visibility === 'everyone'}
          <div class="srow card" style="padding: 10px 12px">
            <div><div class="lbl" style="font-size: 12.5px">Members may</div><div class="hint" style="font-size: 11.5px">Admins and the owner may always write.</div></div>
            <div class="seg" role="group" aria-label="Members may">
              <button class:on={access.everyoneAccess === 'read'} type="button" onclick={() => (access!.everyoneAccess = 'read')}>Read</button>
              <button class:on={access.everyoneAccess === 'write'} type="button" onclick={() => (access!.everyoneAccess = 'write')}>Read and write</button>
            </div>
          </div>
        {:else if access.visibility === 'people'}
          <div class="card" style="padding: 4px 0">
            {#each access.people as p, k (p.id)}
              <div class="srow" style="padding: 8px 12px">
                <span>{p.name || p.id}</span>
                <span style="display: flex; gap: 6px; align-items: center">
                  <select class="sel-f" bind:value={access.people[k].access} aria-label="Access for {p.name}"><option value="read">Read</option><option value="write">Read and write</option></select>
                  <button class="ibtn" type="button" aria-label="Remove {p.name}" onclick={() => (access!.people = access!.people.filter((x) => x.id !== p.id))}><Icon name="x" size={14} /></button>
                </span>
              </div>
            {/each}
            {#if !access.people.length}<p class="hint" style="padding: 8px 12px">Nobody yet: add people below.</p>{/if}
          </div>
          {#if users.length}
            <div style="display: flex; gap: 8px">
              <select class="sel-f tall grow" bind:value={addWho} aria-label="Add a person"><option value="">Add a person…</option>{#each users.filter((u) => u.id !== access?.owner?.id && !access?.people.some((p) => p.id === u.id)) as u (u.id)}<option value={u.id}>{u.display}</option>{/each}</select>
              <button class="btn sm" type="button" disabled={!addWho} onclick={addPerson}>Add</button>
            </div>
          {/if}
        {:else}
          <p class="hint" style="margin: 0">Only its owner sees its photos. Admins see its size and health, never its photos.</p>
        {/if}
        {#if isAdmin() && users.length}
          <div class="field"><label for="la-o">Owner</label>
            <select id="la-o" class="sel-f tall" value={access.owner?.id || ''} onchange={(e) => { const id = (e.currentTarget as HTMLSelectElement).value; access!.owner = { id, name: users.find((u) => u.id === id)?.display }; }}>
              {#each users as u (u.id)}<option value={u.id}>{u.display}</option>{/each}
            </select>
          </div>
        {/if}
        <p class="hint" style="margin: 0; font-size: 11.5px">Making a library more visible shows its photos to more people at once.</p>
        <div class="mfoot"><button class="btn" type="button" onclick={onclose}>Cancel</button><button class="btn pri" type="button" disabled={busy} onclick={saveAccess}>Save</button></div>
      {/if}
    {:else if tab === 'storage'}
      {#if storageError}<div class="note err"><Icon name="alert" /><span>{storageError}</span></div>{/if}
      {#if !storage}
        <span class="spinner"></span>
      {:else}
        <div class="kinds">
          {#each storage.byKind as k (k.kind)}
            <div class="stat"><span class="slabel">{KIND_NAMES[k.kind] || k.kind}</span><span class="v">{n(k.files)}</span><span class="s">{bytes(k.bytes)}</span></div>
          {/each}
          <div class="stat"><span class="slabel">In the trash</span><span class="v">{n(storage.trash.files)}</span><span class="s">{bytes(storage.trash.bytes)}</span></div>
        </div>
        {#if storage.byYear.length}
          <span class="flabel">By year</span>
          <div class="bars" aria-label="Files by year">
            {#each [...storage.byYear].sort((a, b) => (a.year < b.year ? -1 : 1)) as y (y.year)}
              <i style:height="{Math.max(3, (100 * y.files) / Math.max(...storage.byYear.map((x) => x.files)))}%" title="{y.year || 'No date'}: {n(y.files)} files, {bytes(y.bytes)}"></i>
            {/each}
          </div>
          <div class="yrs"><span>{[...storage.byYear].sort((a, b) => (a.year < b.year ? -1 : 1))[0]?.year}</span><span>{[...storage.byYear].sort((a, b) => (a.year < b.year ? -1 : 1)).at(-1)?.year}</span></div>
        {/if}
        {#if !storage.largestFolders.length && lib.visibility === 'private' && lib.owner?.id !== session.user?.id}
          <p class="hint" style="margin: 0">Folder names are private: this is someone else’s private library, so only its size shows here.</p>
        {:else if storage.largestFolders.length}
          <span class="flabel">Largest folders</span>
          <div class="card" style="padding: 4px 0">
            {#each storage.largestFolders.slice(0, 8) as f (f.id)}
              <a class="srow" style="padding: 6px 12px" href="/folders/{f.id}" onclick={onclose}><span class="mono ell">{f.path}</span><span class="t2 num" style="white-space: nowrap">{n(f.files)} files · {bytes(f.bytes)}</span></a>
            {/each}
          </div>
        {/if}
      {/if}
    {:else if tab === 'health'}
      {@const h = health}
      {#if !h}
        <p class="hint">The server’s status is not read yet: open Overview, or wait a moment.</p>
      {:else}
        {#if h.offline}<div class="note err"><Icon name="alert" /><span>{lib.name} is offline: {h.offline}. It comes back by itself when the share is mounted again.</span></div>{/if}
        {#if h.held}<div class="note"><Icon name="alert" /><span>{n(h.held[0])} of {n(h.held[1])} entries gone from the disk are held: that looks like storage that went away. <span class="mono">wirephoto accept-deletions</span> lets them go.</span></div>{/if}
        <div class="card">
          <div class="srow"><div><div class="lbl">Watching for changes</div><div class="hint">{h.watching ? 'Live' : 'Polling every ' + h.poll_seconds + ' s'}{h.watch_note ? ' · ' + h.watch_note : ''}</div></div></div>
          {#if h.stages}
            <div class="srow"><div><div class="lbl">Background work: {h.stages.state}</div><div class="hint">{h.progress}</div></div></div>
            <div class="srow"><div><div class="lbl">Not previewable</div><div class="hint">Files the decoder rejected: listed and downloadable, without a preview.</div></div><span class="num">{n(h.stages.not_previewable)}</span></div>
            <div class="srow"><div><div class="lbl">Previews that failed</div><div class="hint">Tried again after a restart.</div></div><span class="num">{n(h.stages.previews_failed)}</span></div>
            <div class="srow"><div><div class="lbl">Files that could not be hashed</div><div class="hint">Changed while being read, or unreadable; tried again at the next start.</div></div><span class="num">{n(h.stages.hash_failed)}</span></div>
          {/if}
        </div>
        {#if problems.length}
          <span class="flabel">Problems mentioning it</span>
          {#each problems as p (p.time + p.message)}<div class="note" class:err={p.level === 'ERROR'}><Icon name="alert" /><span>{p.message}</span></div>{/each}
        {/if}
      {/if}
      <div class="mfoot"><button class="btn" type="button" disabled={busy} onclick={rescan}><Icon name="refresh" size={14} />Rescan</button></div>
    {:else if tab === 'settings'}
      <form style="display: contents" onsubmit={saveSettings}>
        <div class="two">
          <div class="field"><label for="ls-n">Name</label><input id="ls-n" class="inp" type="text" bind:value={name} required /></div>
          <div class="field"><label for="ls-t">Days in the trash <span class="t3" style="font-weight: 400">(0: until removed by hand)</span></label><input id="ls-t" class="inp num" type="number" min="0" bind:value={trashDays} /></div>
        </div>
        <div class="field"><label for="ls-q">Storage quota</label><input id="ls-q" class="inp" type="text" bind:value={quota} placeholder="None, or like 2 TB" /></div>
        {#if lib.usage}<UsageBar used={lib.usage.bytes} quota={parseSize(quota)} trash={lib.usage.trashBytes || 0} />{/if}
        <p class="hint" style="margin: 0; font-size: 11.5px">Over its quota, wirephoto’s own uploads and copies into it are refused, with the numbers; files added on disk still appear.</p>
        <label class="check"><button class="tog" class:on={readOnly} type="button" role="switch" aria-checked={readOnly} aria-label="Read-only" onclick={() => (readOnly = !readOnly)}></button>Read-only</label>
        {#if setError}<div class="note err"><Icon name="alert" /><span>{setError}</span></div>{/if}
        <div class="mfoot"><button class="btn" type="button" onclick={onclose}>Cancel</button><button class="btn pri" type="submit" disabled={busy || !name.trim()}>Save</button></div>
      </form>
    {:else}
      <p class="hint" style="margin: 0">Detaching stops serving {lib.name}: apps and people no longer see it, and its albums’ photos show as unavailable until it is added again. Its files on disk are untouched.</p>
      {#if lib.path}<p class="mono t2" style="margin: 0">{lib.path}</p>{/if}
      <div class="mfoot"><button class="btn" type="button" onclick={onclose}>Keep it</button><button class="btn pri" type="button" disabled={busy} onclick={detach}>Detach {lib.name}</button></div>
    {/if}
  </Modal>
{/if}

<style>
  .kinds {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(110px, 1fr));
    gap: 8px;
  }
  .kinds .v {
    font-size: 18px;
  }
  .bars {
    display: flex;
    align-items: flex-end;
    gap: 3px;
    height: 72px;
  }
  .bars i {
    flex: 1;
    background: rgba(var(--accent-rgb), 0.55);
    border-radius: 2px 2px 0 0;
    min-height: 2px;
  }
  .bars i:hover {
    background: var(--accent);
  }
  .yrs {
    display: flex;
    justify-content: space-between;
    font-size: 10px;
    color: var(--text-3);
    margin-top: -8px;
  }
  .two {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }
  .pick {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 220px;
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 4px;
  }
  .ltabs {
    display: flex;
    gap: 16px;
    border-bottom: 1px solid var(--border);
  }
  .ltabs button {
    border: 0;
    background: none;
    padding: 0 0 10px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-2);
    position: relative;
  }
  .ltabs button.on {
    color: var(--text-1);
  }
  .ltabs button.on::after {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    bottom: -1px;
    height: 2px;
    background: var(--accent);
    border-radius: 1px;
  }
  .check {
    display: flex;
    gap: 10px;
    align-items: center;
    font-size: 12px;
    color: var(--text-2);
  }
  .linkish {
    border: 0;
    background: none;
    padding: 0;
    color: var(--accent-hover);
    font-size: inherit;
    font-weight: 500;
  }
</style>

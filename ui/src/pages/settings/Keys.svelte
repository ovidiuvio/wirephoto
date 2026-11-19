<script lang="ts">
  // Settings › Keys (1.12.2): how apps reach this server. Admins see every key (/v1/admin/keys), members their own
  // (/v1/keys). A key is made from a preset, shown once with a connection link and its QR code, and revoked here.
  import { untrack } from 'svelte';
  import Icon from '../../components/Icon.svelte';
  import Modal from '../../components/Modal.svelte';
  import type { IconName } from '../../lib/icons';
  import { api, type Key, type NewKey } from '../../lib/api';
  import { ago, shortDate } from '../../lib/format';
  import { router, setQuery } from '../../lib/router.svelte';
  import { isAdmin, libraryById, session } from '../../lib/session.svelte';
  import { fail, toast } from '../../lib/toast.svelte';
  import { qrPath as makeQr } from '../../lib/qr';
  import FolderPicker from '../../components/FolderPicker.svelte';
  import type { Entry } from '../../lib/api';

  const admin = isAdmin();
  let keys = $state<Key[] | null>(null);
  let error = $state<string | null>(null);

  async function load() {
    try {
      keys = (await api.keys(admin)).items.sort((a, b) => b.created - a.created);
      error = null;
    } catch (e) {
      error = (e as Error).message;
      keys = [];
    }
  }
  $effect(() => {
    void load();
  });

  type Can = 'read' | 'write' | 'annotate' | 'upload' | 'monitor';
  interface Preset {
    id: string;
    name: string;
    sub: string;
    icon: IconName;
    keyName: string;
    origin: string;
    can: Can;
    folders: boolean;
    foldersHint: string;
    oneLibrary?: boolean;
    adminOnly?: boolean;
  }

  const PRESETS: Preset[] = [
    { id: 'lith', name: 'lith', sub: 'Browser editor · read and write', icon: 'sliders', keyName: 'lith on this computer', origin: 'https://lith.example.com', can: 'write', folders: true, foldersHint: 'lith trashes only folders and keys its edits by content: safe to turn on.' },
    { id: 'lithmakase', name: 'lithmakase', sub: 'Desktop editor · ratings, flags, labels too', icon: 'monitor', keyName: 'lithmakase', origin: '', can: 'annotate', folders: false, foldersHint: 'Keep off for now: lithmakase can delete a single photo, which in an album would trash the original.' },
    { id: 'script', name: 'Script, read-only', sub: 'curl, backups, indexing elsewhere', icon: 'code', keyName: 'Backup script', origin: '', can: 'read', folders: false, foldersHint: 'Scripts see albums as folders under Albums.' },
    { id: 'frame', name: 'Photo frame', sub: 'Previews of what it is given', icon: 'frame', keyName: 'Living room frame', origin: '', can: 'read', folders: false, foldersHint: 'A frame key will see only its albums once albums are here.' },
    { id: 'phone', name: 'Phone uploader', sub: 'Uploads into one folder, reads nothing', icon: 'phone', keyName: 'Phone', origin: '', can: 'upload', folders: false, foldersHint: 'Uploads go to one folder; albums do not apply.' },
    { id: 'monitor', name: 'Monitoring', sub: 'Status and metrics for Home Assistant', icon: 'pulse', keyName: 'Monitoring', origin: '', can: 'monitor', folders: false, foldersHint: 'Not used by monitoring.', adminOnly: true },
  ];
  const presets = PRESETS.filter((p) => admin || !p.adminOnly);

  const CAN: { id: Can; label: string }[] = [
    { id: 'read', label: 'Read' },
    { id: 'write', label: 'Read and write' },
    { id: 'annotate', label: 'Read, write and annotate' },
    { id: 'upload', label: 'Upload' },
    ...(admin ? [{ id: 'monitor' as Can, label: 'Server status, read only' }] : []),
  ];
  const EXPIRES = [
    { id: 0, label: 'Never' },
    { id: 30, label: '30 days' },
    { id: 90, label: '90 days' },
    { id: 365, label: 'A year' },
  ];

  let form = $state<null | { preset: Preset; name: string; origin: string; can: Can; libs: string; expires: number; folders: boolean; busy: boolean; error: string; folder: Entry | null }>(null);
  let made = $state<null | { key: Key; token: string; preset: Preset }>(null);
  let revoking = $state<Key | null>(null);

  function start(p: Preset) {
    form = { preset: p, name: uniqueName(p.keyName), origin: p.origin, can: p.can, libs: p.oneLibrary ? session.libraries.find((l) => !l.readOnly)?.id || '' : '', expires: 0, folders: p.folders, busy: false, error: '', folder: null };
  }

  function uniqueName(base: string) {
    const taken = new Set((keys || []).map((k) => k.name));
    if (!taken.has(base)) return base;
    for (let i = 2; ; i++) if (!taken.has(base + ' ' + i)) return base + ' ' + i;
  }

  // ?new=lith opens the dialog on that preset (the command palette's "Create key for lith").
  let asked = false;
  $effect(() => {
    const k = keys;
    if (!k || asked) return;
    asked = true;
    untrack(() => {
      const want = router.route.query.get('new');
      if (!want) return;
      const p = presets.find((x) => x.id === want);
      if (p) start(p);
      setTimeout(() => setQuery({ new: null }), 0);
    });
  });

  function body(): NewKey {
    const f = form!;
    if (f.can === 'upload') {
      return { name: f.name.trim(), uploadTo: f.folder?.id, ...(f.expires ? { expires: Math.floor(Date.now() / 1000) + f.expires * 86400 } : {}) };
    }
    const scopes: string[] = [];
    let scope: 'read' | 'write' = 'read';
    if (f.can === 'write' || f.can === 'annotate') scope = 'write';
    if (f.can === 'annotate') scopes.push('annotate');
    if (f.can === 'monitor') scopes.push('admin:read');
    return {
      name: f.name.trim(),
      scope,
      ...(scopes.length ? { scopes } : {}),
      ...(f.libs ? { libraries: [f.libs] } : {}),
      ...(f.origin.trim() ? { origin: f.origin.trim() } : {}),
      ...(f.expires ? { expires: Math.floor(Date.now() / 1000) + f.expires * 86400 } : {}),
      albumFolders: f.folders,
    };
  }

  async function create(e: Event) {
    e.preventDefault();
    if (!form) return;
    form.busy = true;
    form.error = '';
    try {
      if (form.can === 'upload' && !form.folder) throw new Error('Choose the folder it uploads into.');
      // Upload-only keys are made at /v1/keys, by the person whose folder it is.
      const r = await api.createKey(form.can === 'upload' ? false : admin, body());
      made = { ...r, preset: form.preset };
      form = null;
      void load();
    } catch (err) {
      if (form) {
        form.busy = false;
        form.error = (err as Error).message;
      }
    }
  }

  async function revoke(k: Key) {
    revoking = null;
    try {
      await api.revokeKey(admin, k.id);
      keys = (keys || []).filter((x) => x.id !== k.id);
      toast({ title: 'Revoked “' + k.name + '”', message: 'Apps using it, and every link it handed out, stopped at once.' });
    } catch (e) {
      fail('Could not revoke the key', e);
    }
  }

  // The folders upload-only keys go into, by name.
  let folderNames = $state<Record<string, string>>({});
  $effect(() => {
    for (const k of keys || []) {
      const f = k.uploadTo;
      if (!f || folderNames[f]) continue;
      folderNames[f] = '…';
      api.entry(f).then((e) => (folderNames[f] = (libraryById(e.library)?.name || '') + e.path.replace(/\//g, ' › ')), () => (folderNames[f] = 'a folder that is gone'));
    }
  });

  function what(k: Key): string {
    if (k.uploadTo) return 'Upload only · into ' + (folderNames[k.uploadTo] || 'a folder') + ' · reads nothing';
    const can = k.scopes.includes('admin:read') || k.scopes.includes('admin') ? (k.scopes.includes('admin') ? 'Admin' : 'Server status') : k.scope === 'write' ? (k.scopes.includes('annotate') ? 'Write and annotate' : k.scopes.includes('upload') ? 'Upload' : 'Write') : 'Read';
    const libs = k.libraries?.length ? k.libraries.map((id) => libraryById(id)?.name || id).join(', ') : 'all libraries';
    return can + ' · ' + libs + (k.origin ? ' · from ' + k.origin : '') + (k.albumFolders ? ' · albums as folders' : '');
  }

  // The connection link (proposal 10.3): the server and the key together; the key after the #, which browsers
  // never send and servers never log.
  const link = $derived(made ? 'https://' + location.host + '/connect#key=' + encodeURIComponent(made.token) + '&name=' + encodeURIComponent(session.state?.name || 'wirephoto') : '');

  let qrPath = $state('');
  let qrSize = $state(0);
  $effect(() => {
    const text = link;
    qrPath = '';
    if (!text) return;
    void makeQr(text).then((q) => {
      qrSize = q.size;
      qrPath = q.d;
    });
  });

  let copied = $state('');
  async function copy(text: string, what: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = what;
      setTimeout(() => (copied = ''), 1600);
    } catch {
      fail('Could not copy', new Error('Select the text and copy it by hand.'));
    }
  }
</script>

<div style="display: flex; align-items: flex-start; gap: 12px">
  <div class="grow">
    <h1 class="h1">Keys</h1>
    <p class="lead">How apps reach this server. Each key is shown once, kept only as a hash, and does no more than the person who owns it may. Keys made with <span class="mono">wirephoto keys create</span> appear here too.</p>
  </div>
  <button class="btn pri" type="button" onclick={() => start(presets[0])}><Icon name="plus" size={14} />Create key</button>
</div>

{#if error}<div class="note err" style="margin-bottom: 12px"><Icon name="alert" /><span>{error}</span></div>{/if}

<div class="card" role="table" aria-label="Keys">
  <div class="krow khead" role="row"><span role="columnheader">Key</span><span class="hm" role="columnheader">Owner</span><span class="hm" role="columnheader">Last used</span><span class="hm" role="columnheader">Made</span><span class="hm" role="columnheader">Expires</span><span role="columnheader"></span></div>
  {#if keys === null}
    <div class="krow"><span class="spinner"></span></div>
  {:else}
    {#each keys as k (k.id)}
      <div class="krow" role="row">
        <div class="kname" role="cell"><b>{k.name}{#if k.disabled}<span class="pill err" style="margin-left: 6px">DISABLED</span>{/if}</b><span>{what(k)}</span></div>
        <span class="hm" role="cell">{k.ownerName || (k.owner ? k.owner : '—')}</span>
        <span class="hm t2" role="cell">{ago(k.lastUsed)}</span>
        <span class="hm t2" role="cell">{shortDate(new Date(k.created * 1000))}</span>
        <span class="hm t2" role="cell">{k.expires ? (k.expires * 1000 < Date.now() ? 'Expired' : shortDate(new Date(k.expires * 1000))) : 'Never'}</span>
        <div class="kacts" role="cell"><button class="btn sm ghost danger" type="button" onclick={() => (revoking = k)}>Revoke</button></div>
      </div>
    {/each}
    {#if !keys.length && !error}
      <div style="padding: 14px">
        <button class="start" type="button" onclick={() => start(presets[0])}><Icon name="key" /><div><b>Connect an app</b><span>lith, lithmakase, a script, a photo frame or a phone: each gets its own key.</span></div></button>
      </div>
    {/if}
  {/if}
</div>
<p class="hint" style="margin-top: 12px">Revoking a key stops it and every link it handed out at once. Keys you make keep working exactly as keys made with the command always have.</p>

{#if form}
  <Modal onclose={() => (form = null)} width={820} icon="key" asideTitle="Create a key" label="Create a key">
    {#snippet aside()}
      <p>Start from what the key is for; everything can be adjusted.</p>
      <p>A key bound to a browser origin is refused from any other origin, so a copied key is no use to another site.</p>
    {/snippet}
    <form style="display: contents" onsubmit={create}>
      <div class="head"><h2>What is it for?</h2><button class="mclose" type="button" aria-label="Close" onclick={() => (form = null)}><Icon name="x" size={14} /></button></div>
      <div class="presets">
        {#each presets as p (p.id)}
          <button class="preset" class:on={form.preset.id === p.id} type="button" onclick={() => start(p)}><span class="pt"><Icon name={p.icon} /></span><b>{p.name}</b><span class="sub">{p.sub}</span></button>
        {/each}
      </div>
      <div class="kgrid">
        <div class="field"><label for="kn">Name</label><input id="kn" class="inp" type="text" bind:value={form.name} required maxlength="64" /></div>
        {#if form.can !== 'upload'}<div class="field"><label for="ko">Browser origin</label><input id="ko" class="inp" type="text" bind:value={form.origin} placeholder="None: scripts and desktop apps" autocomplete="off" spellcheck="false" /></div>{/if}
        <div class="field"><label for="ks">Can</label><select id="ks" class="sel-f tall" bind:value={form.can}>{#each CAN as c (c.id)}<option value={c.id}>{c.label}</option>{/each}</select></div>
        {#if form.can !== 'upload'}
          <div class="field"><label for="kl">Sees</label><select id="kl" class="sel-f tall" bind:value={form.libs} disabled={form.can === 'monitor'}>
            <option value="">{form.can === 'monitor' ? 'The server' : 'All libraries you may use'}</option>
            {#each session.libraries as l (l.id)}<option value={l.id}>{l.name} only</option>{/each}
          </select></div>
        {/if}
      </div>
      {#if form.can === 'upload'}
        <span class="flabel">Uploads into</span>
        <FolderPicker bind:value={form.folder} />
        <p class="hint" style="margin: 0; font-size: 11.5px">The key can put files into this folder and do nothing else: it lists nothing and reads nothing, not even what it uploaded.</p>
      {/if}
      <div style="display: flex; align-items: center; gap: 10px; flex-wrap: wrap">
        <span class="flabel">Expires</span>
        <div class="seg" role="group" aria-label="Expires">{#each EXPIRES as x (x.id)}<button class:on={form.expires === x.id} type="button" onclick={() => (form!.expires = x.id)}>{x.label}</button>{/each}</div>
      </div>
      {#if form.can !== 'upload'}
      <div class="srow card" style="padding: 10px 12px">
        <div><div class="lbl" style="font-size: 12.5px">Show albums as folders</div><div class="hint" style="font-size: 11.5px">{form.preset.foldersHint}</div></div>
        <button class="tog" class:on={form.folders} type="button" role="switch" aria-label="Show albums as folders" aria-checked={form.folders} onclick={() => (form!.folders = !form!.folders)}></button>
      </div>
      {/if}
      {#if form.error}<div class="note err"><Icon name="alert" /><span>{form.error}</span></div>{/if}
      <div class="mfoot"><button class="btn" type="button" onclick={() => (form = null)}>Cancel</button><button class="btn pri" type="submit" disabled={form.busy || !form.name.trim()}>{form.busy ? 'Creating…' : 'Create key'}</button></div>
    </form>
  </Modal>
{/if}

{#if made}
  <Modal onclose={() => (made = null)} width={820} icon="key" asideTitle="Create a key" label="The new key">
    {#snippet aside()}
      <p>Paste the link into the app’s Add server dialog, or scan it with the phone.</p>
      <p>A key bound to a browser origin is refused from any other origin.</p>
    {/snippet}
    <div class="head"><h2 class="ell">{made.key.name} is ready</h2><button class="mclose" type="button" aria-label="Close" onclick={() => (made = null)}><Icon name="x" size={14} /></button></div>
    <div class="note"><Icon name="alert" /><span>This is the only time the key is shown. The server keeps only its hash; lose it and make a new one.</span></div>
    <div class="once">
      <span class="flabel">Connection link: paste it into the app’s Add server dialog, or scan it</span>
      <div style="display: flex; gap: 14px; align-items: center">
        <svg class="qr" viewBox="-2 -2 {qrSize + 4} {qrSize + 4}" role="img" aria-label="QR code of the connection link" shape-rendering="crispEdges"><path fill="#111113" d={qrPath} /></svg>
        <div style="flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 8px">
          <div class="secret"><span class="mono ell grow">{link}</span><button class="btn sm" type="button" onclick={() => copy(link, 'link')}><Icon name={copied === 'link' ? 'check' : 'copy'} size={14} />{copied === 'link' ? 'Copied' : 'Copy'}</button></div>
          <span class="hint" style="font-size: 11px">The key is after the #, which browsers never send and servers never log.</span>
          <span class="flabel" style="margin-top: 4px">The key alone</span>
          <div class="secret"><span class="mono ell grow">{made.token}</span><button class="btn sm" type="button" onclick={() => copy(made!.token, 'key')}><Icon name={copied === 'key' ? 'check' : 'copy'} size={14} />{copied === 'key' ? 'Copied' : 'Copy'}</button></div>
        </div>
      </div>
    </div>
    <div class="mfoot"><button class="btn pri" type="button" data-autofocus onclick={() => (made = null)}>Done</button></div>
  </Modal>
{/if}

{#if revoking}
  <Modal title="Revoke “{revoking.name}”?" onclose={() => (revoking = null)}>
    <p class="hint" style="margin: 0">Apps using it stop at once, and so do the preview and download links it handed out. This cannot be undone: a new key has to be made and pasted into the app again.</p>
    <div class="mfoot"><button class="btn" type="button" data-autofocus onclick={() => (revoking = null)}>Keep it</button><button class="btn pri" type="button" onclick={() => revoke(revoking!)}>Revoke</button></div>
  </Modal>
{/if}

<style>
  .kname b {
    display: block;
    font-size: 13px;
    font-weight: 600;
  }
  .kname span {
    display: block;
    font-size: 11px;
    color: var(--text-2);
    margin-top: 2px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .krow {
    display: grid;
    grid-template-columns: minmax(0, 2.2fr) minmax(0, 0.9fr) 100px 90px 90px 90px;
    align-items: center;
    gap: 14px;
    padding: 10px 14px;
    font-size: 12.5px;
  }
  .krow + .krow {
    border-top: 1px solid rgba(255, 255, 255, 0.08);
  }
  .krow:hover {
    background: rgba(255, 255, 255, 0.02);
  }
  .khead {
    font-size: 10px;
    font-weight: 800;
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--text-3);
    padding-top: 12px;
    padding-bottom: 10px;
  }
  .khead:hover {
    background: none;
  }
  .kacts {
    text-align: right;
    white-space: nowrap;
    opacity: 0;
    transition: opacity var(--fast);
  }
  .krow:hover .kacts,
  .krow:focus-within .kacts {
    opacity: 1;
  }
  .presets {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 4px;
  }
  .kgrid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }
  .once {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  @media (max-width: 767px) {
    .presets,
    .kgrid {
      grid-template-columns: minmax(0, 1fr);
    }
    .krow {
      grid-template-columns: minmax(0, 1fr) auto;
    }
    .krow .hm {
      display: none;
    }
    .kacts {
      opacity: 1;
    }
  }
</style>

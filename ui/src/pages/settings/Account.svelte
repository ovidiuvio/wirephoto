<script lang="ts">
  // Settings › Account (1.12): the name others see, the password, where one's uploads go, storage used against the
  // quota, the accent (kept on the server, so it follows to every device), signing out.
  import Icon from '../../components/Icon.svelte';
  import Avatar from '../../components/Avatar.svelte';
  import Modal from '../../components/Modal.svelte';
  import UsageBar from '../../components/UsageBar.svelte';
  import FolderPicker from '../../components/FolderPicker.svelte';
  import Sessions from '../../components/Sessions.svelte';
  import { ACCENTS, saveAccent, savedAccent } from '../../lib/accent';
  import { api, type Entry, type Usage } from '../../lib/api';
  import { navigate } from '../../lib/router.svelte';
  import { libraryById, session, signOut } from '../../lib/session.svelte';
  import { fail, toast } from '../../lib/toast.svelte';

  let accent = $state(session.user?.accent || savedAccent());
  const plain = location.protocol === 'http:';

  async function pick(id: string) {
    accent = id;
    saveAccent(id);
    try {
      const r = await api.updateMe({ accent: id });
      session.user = r.user;
    } catch {
      /* kept on this device */
    }
  }

  let usage = $state<Usage | null>(null);
  let uploadTo = $state<Entry | null>(null);
  let uploadToId = $state<string | null>(null);
  async function loadMe() {
    try {
      const m = await api.meFull();
      usage = m.usage;
      uploadToId = m.uploadTo;
      uploadTo = m.uploadTo ? await api.entry(m.uploadTo).catch(() => null) : null;
    } catch {
      /* shown without */
    }
  }
  void loadMe();

  let edit = $state<null | { kind: 'name' | 'password' | 'uploads'; display: string; current: string; password: string; folder: Entry | null; busy: boolean; error: string }>(null);
  const blank = { display: '', current: '', password: '', folder: null, busy: false, error: '' };

  async function save(e: Event) {
    e.preventDefault();
    if (!edit) return;
    edit.busy = true;
    edit.error = '';
    try {
      if (edit.kind === 'name') {
        session.user = (await api.updateMe({ display: edit.display.trim() })).user;
        toast({ title: 'You are shown as ' + session.user.display });
      } else if (edit.kind === 'password') {
        if (edit.password.length < 10) throw new Error('A password is at least 10 characters.');
        await api.updateMe({ password: edit.password, current: edit.current });
        toast({ title: 'Password changed', message: 'Other sessions stay signed in until they sign out.' });
      } else {
        await api.updateMe({ uploadTo: edit.folder?.id || null });
        await loadMe();
        toast({ title: 'Your uploads go to ' + (edit.folder ? (libraryById(edit.folder.library)?.name || '') + edit.folder.path.replace(/\//g, ' › ') : 'your own library') });
      }
      edit = null;
    } catch (err) {
      if (edit) {
        edit.busy = false;
        edit.error = (err as Error).message;
      }
    }
  }

  async function out() {
    await signOut();
    navigate('/login', { replace: true });
  }

  const roles: Record<string, string> = {
    owner: 'Owner: can do everything, including emptying the trash',
    admin: 'Admin: manages libraries, keys and people',
    member: 'Member: sees the libraries shared with them',
  };
</script>

<h1 class="h1">Account</h1>
<p class="lead">You, on this server. Your accent colour follows you to every device.</p>

<div class="card">
  <div class="srow">
    <div style="display: flex; gap: 12px; align-items: center">
      <Avatar name={session.user?.display || '?'} size={36} />
      <div><div class="lbl">{session.user?.display}</div><div class="hint">Signs in as <span class="mono">{session.user?.name}</span> · {roles[session.user?.role || 'member']}</div></div>
    </div>
    <button class="btn" type="button" onclick={out}><Icon name="logout" size={14} />Sign out</button>
  </div>
  <div class="srow">
    <div><div class="lbl">Shown as</div><div class="hint">{session.user?.display}: the name others see on albums and shares.</div></div>
    <button class="btn sm" type="button" onclick={() => (edit = { ...blank, kind: 'name', display: session.user?.display || '' })}>Change</button>
  </div>
  <div class="srow">
    <div><div class="lbl">Password</div><div class="hint">At least 10 characters.</div></div>
    <button class="btn sm" type="button" onclick={() => (edit = { ...blank, kind: 'password' })}>Change</button>
  </div>
  <div class="srow">
    <div><div class="lbl">Where your uploads go</div><div class="hint">{uploadTo ? (libraryById(uploadTo.library)?.name || '') + uploadTo.path.replace(/\//g, ' › ') + ', a folder per day' : uploadToId ? 'A folder that is gone: your own library is used' : 'Your own library, Uploads › <date> (made on your first upload), else the first library you may write'}</div></div>
    <button class="btn sm" type="button" onclick={() => (edit = { ...blank, kind: 'uploads', folder: uploadTo })}>Change</button>
  </div>
  <div class="srow">
    <div style="flex: 1; min-width: 0"><div class="lbl">Storage</div><div class="hint" style="margin-bottom: 8px">What you own, plus what you put into others’ libraries; your trash does not count.</div>{#if usage}<UsageBar used={usage.bytes} quota={usage.quota} />{/if}</div>
  </div>
  {#if plain}
    <div class="srow">
      <div><div class="lbl"><Icon name="lock" size={14} />This connection is not encrypted</div><div class="hint">Signing in here sends your password as plain text. A certificate in wirephoto.toml, or a proxy with TLS in front, fixes it.</div></div>
    </div>
  {/if}
</div>

<h2 class="h2">Where you are signed in</h2>
<Sessions />

<h2 class="h2">Appearance <span class="t3" style="font-weight: 400; font-size: 12px">· yours, on every device</span></h2>
<div class="card">
  <div class="sw" role="radiogroup" aria-label="Accent">
    {#each ACCENTS as a (a.id)}
      <button class="swt" class:on={accent === a.id} type="button" role="radio" aria-checked={accent === a.id} onclick={() => pick(a.id)} style:color="rgb({a.rgb.join(',')})">
        <i style:background="rgb({a.rgb.join(',')})"></i><span>{a.label}</span>
      </button>
    {/each}
  </div>
  <div class="srow">
    <div><div class="lbl">Preview</div><div class="hint">The accent marks what is on, selected or primary, nothing else.</div></div>
    <div style="display: flex; gap: 8px; align-items: center"><span class="chip on">Selected</span><button class="tog on" type="button" aria-label="Example toggle" aria-pressed="true"></button><button class="btn pri sm" type="button">Primary</button></div>
  </div>
</div>

{#if edit}
  <Modal title={edit.kind === 'name' ? 'Your name' : edit.kind === 'password' ? 'Change your password' : 'Where your uploads go'} onclose={() => (edit = null)} width={edit.kind === 'uploads' ? 520 : undefined}>
    <form style="display: contents" onsubmit={save}>
      {#if edit.kind === 'name'}
        <div class="field"><label for="a-d">Shown as</label><input id="a-d" class="inp" type="text" bind:value={edit.display} required /></div>
      {:else if edit.kind === 'password'}
        <div class="field"><label for="a-c">Current password</label><input id="a-c" class="inp" type="password" autocomplete="current-password" bind:value={edit.current} required /></div>
        <div class="field"><label for="a-p">New password</label><input id="a-p" class="inp" type="password" autocomplete="new-password" bind:value={edit.password} required minlength="10" /></div>
      {:else}
        <p class="hint" style="margin: 0">Uploads from the toolbar and the timeline go into a folder per day here.</p>
        <FolderPicker bind:value={edit.folder} start={uploadToId} />
      {/if}
      {#if edit.error}<div class="note err"><Icon name="alert" /><span>{edit.error}</span></div>{/if}
      <div class="mfoot">
        {#if edit.kind === 'uploads' && uploadToId}<button class="btn ghost" type="button" style="margin-right: auto" onclick={() => { if (edit) edit.folder = null; }}>Back to my own library</button>{/if}
        <button class="btn" type="button" onclick={() => (edit = null)}>Cancel</button>
        <button class="btn pri" type="submit" disabled={edit.busy}>Save</button>
      </div>
    </form>
  </Modal>
{/if}

<style>
  .sw {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(78px, 1fr));
    gap: 8px;
    padding: 14px 16px;
  }
  .swt {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 10px 4px 8px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: none;
    font-size: 11px;
  }
  .swt span {
    color: var(--text-2);
  }
  .swt:hover {
    background: rgba(255, 255, 255, 0.04);
  }
  .swt:hover span,
  .swt.on span {
    color: var(--text-1);
  }
  .swt i {
    width: 22px;
    height: 22px;
    border-radius: 11px;
    display: block;
  }
  .swt.on {
    border-color: rgba(255, 255, 255, 0.3);
  }
  .swt.on i {
    box-shadow: 0 0 0 2px #1c1c1e, 0 0 0 4px currentColor;
  }
</style>

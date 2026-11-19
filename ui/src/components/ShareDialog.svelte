<script lang="ts">
  // The share dialog (1.7): people (albums and sets: viewer, contributor, editor) and a link (any target, folders and
  // smart albums link only), with expiry, a password, what guests may do and the largest preview they get. A link's
  // address is shown once, when it is made or renewed, with Copy and a QR code.
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';
  import { api, type AdminUser, type LinkOptions, type Share, type ShareAllow, type ShareRole } from '../lib/api';
  import { n, shortDate } from '../lib/format';
  import { isAdmin, session } from '../lib/session.svelte';
  import { fail, toast } from '../lib/toast.svelte';
  import { qrPath } from '../lib/qr';

  let { target, kind, name, onclose }: { target: string; kind: 'album' | 'smart' | 'set' | 'folder'; name: string; onclose: () => void } = $props();

  const people = $derived(kind !== 'folder');
  let shares = $state<Share[] | null>(null);
  let error = $state('');
  let busy = $state(false);
  let users = $state<AdminUser[]>([]);
  // Whom one may share with: everyone with an account (GET /v1/people), or the admin list on older servers.
  api.people().then(
    (r) => (users = r.items.map((u) => ({ ...u, role: 'member', created: 0, disabled: false, invited: false }) as AdminUser)),
    () => {
      if (isAdmin()) api.users().then((r) => (users = r.items.filter((u) => !u.disabled)), () => {});
    },
  );

  async function load() {
    try {
      shares = (await api.shares(target)).items;
    } catch (e) {
      error = (e as Error).message;
      shares = [];
    }
  }
  void load();

  const memberShare = $derived((shares || []).find((s) => s.members.length) || null);
  const linkShare = $derived((shares || []).find((s) => s.link) || null);

  // ---- people ----
  let members = $state<{ user: string; role: ShareRole; label: string }[]>([]);
  let membersFrom = '';
  $effect(() => {
    const s = memberShare;
    const key = s ? s.id + s.members.map((m) => m.user + m.role).join() : '';
    if (key === membersFrom) return;
    membersFrom = key;
    members = s ? s.members.map((m) => ({ user: m.user, role: m.role, label: m.display || m.name || m.user })) : [];
  });
  let who = $state('');
  let role = $state<ShareRole>('viewer');
  const dirty = $derived(JSON.stringify(members.map((m) => [m.user, m.role])) !== JSON.stringify((memberShare?.members || []).map((m) => [m.user, m.role])));

  function addMember() {
    const w = who.trim();
    if (!w) return;
    const u = users.find((x) => x.id === w || x.name === w);
    if (!members.some((m) => m.user === (u?.id || w))) members = [...members, { user: u?.id || w, role, label: u?.display || w }];
    who = '';
  }

  async function saveMembers() {
    busy = true;
    error = '';
    try {
      const list = members.map((m) => ({ user: m.user, role: m.role }));
      if (memberShare) {
        if (list.length || memberShare.link) await api.updateShare(memberShare.id, { members: list });
        else await api.revokeShare(memberShare.id);
      } else if (list.length) await api.createShare({ target, members: list });
      await load();
      toast({ title: list.length ? 'Shared “' + name + '” with ' + n(list.length) + (list.length === 1 ? ' person' : ' people') : 'No longer shared with people', message: list.length ? 'It shows in their Shared with me.' : undefined });
    } catch (e) {
      error = (e as Error).message;
    } finally {
      busy = false;
    }
  }

  // ---- link ----
  const ALLOWS: { id: ShareAllow; label: string; hint: string }[] = [
    { id: 'originals', label: 'Download originals', hint: 'Else previews only' },
    { id: 'zip', label: 'Download all as a zip', hint: '' },
    { id: 'dates', label: 'Show capture dates', hint: '' },
    { id: 'captions', label: 'Show captions', hint: '' },
  ];
  const EXPIRES = [
    { id: 0, label: 'Never' },
    { id: 1, label: 'A day' },
    { id: 7, label: 'A week' },
    { id: 30, label: 'A month' },
  ];
  let opts = $state<{ expires: number; keepExpiry: boolean; password: string; clearPassword: boolean; allow: ShareAllow[]; maxPreview: number; title: string }>({
    expires: 0,
    keepExpiry: false,
    password: '',
    clearPassword: false,
    allow: ['dates', 'captions'],
    maxPreview: 2560,
    title: '',
  });
  let optsFrom = '';
  $effect(() => {
    const l = linkShare?.link;
    const key = linkShare ? linkShare.id + JSON.stringify(l) : '';
    if (key === optsFrom) return;
    optsFrom = key;
    if (l) opts = { expires: 0, keepExpiry: !!l.expires, password: '', clearPassword: false, allow: [...l.allow], maxPreview: l.maxPreview || 2560, title: l.title || '' };
  });
  let url = $state<string | null>(null);
  let qr = $state<{ d: string; size: number } | null>(null);
  $effect(() => {
    qr = null;
    if (url) void qrPath(url).then((q) => (qr = q));
  });

  function linkBody(): LinkOptions {
    const b: LinkOptions = { allow: opts.allow, maxPreview: opts.maxPreview, title: opts.title.trim() || null };
    if (!opts.keepExpiry) b.expires = opts.expires ? new Date(Date.now() + opts.expires * 864e5).toISOString() : null;
    if (opts.password) b.password = opts.password;
    else if (opts.clearPassword) b.password = null;
    return b;
  }

  async function makeLink(renew = false) {
    busy = true;
    error = '';
    try {
      const s = linkShare ? await api.updateShare(linkShare.id, { link: { ...linkBody(), ...(renew ? { renew: true } : {}) } }) : await api.createShare({ target, link: linkBody() });
      if (s.url) url = location.origin + s.url;
      opts.password = '';
      await load();
      if (!s.url) toast({ title: 'Saved the link’s options' });
    } catch (e) {
      error = (e as Error).message;
    } finally {
      busy = false;
    }
  }

  async function linkOff() {
    if (!linkShare) return;
    busy = true;
    try {
      if (linkShare.members.length) await api.updateShare(linkShare.id, { link: null });
      else await api.revokeShare(linkShare.id);
      url = null;
      await load();
      toast({ title: 'The link stopped working', message: 'Anyone who had it now gets “not found”.' });
    } catch (e) {
      fail('Could not turn the link off', e);
    } finally {
      busy = false;
    }
  }

  function toggleAllow(a: ShareAllow) {
    opts.allow = opts.allow.includes(a) ? opts.allow.filter((x) => x !== a) : [...opts.allow, a];
  }

  async function copy() {
    if (!url) return;
    try {
      await navigator.clipboard.writeText(url);
      toast({ kind: 'info', title: 'Copied the link' });
    } catch {
      fail('Could not copy', new Error('Select the link and copy it by hand.'));
    }
  }
</script>

<Modal onclose={onclose} width={820} icon="share" asideTitle="Share" label="Share {name}">
  {#snippet aside()}
    <p>{people ? 'People you share with see it in their Shared with me; contributors can add photos and upload, editors can also remove, reorder and rename.' : 'A folder is shared by link only.'}</p>
    <p>A link works for anyone who has it, without an account, until it expires or you turn it off.</p>
  {/snippet}
  <div class="head"><h2 class="ell">Share “{name}”</h2><button class="mclose" type="button" aria-label="Close" onclick={onclose}><Icon name="x" size={14} /></button></div>
  {#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
  {#if shares === null}
    <span class="spinner"></span>
  {:else}
    {#if people}
      <span class="flabel">People</span>
      <div class="card" style="padding: 4px 0">
        {#each members as m, k (m.user)}
          <div class="srow" style="padding: 6px 12px">
            <span class="ell">{m.label}</span>
            <span style="display: flex; gap: 6px; align-items: center">
              <select class="sel-f" bind:value={members[k].role} aria-label="Role of {m.label}">
                <option value="viewer">Viewer</option><option value="contributor">Contributor</option><option value="editor">Editor</option>
              </select>
              <button class="ibtn" type="button" aria-label="Stop sharing with {m.label}" onclick={() => (members = members.filter((x) => x.user !== m.user))}><Icon name="x" size={14} /></button>
            </span>
          </div>
        {/each}
        {#if !members.length}<p class="hint" style="padding: 6px 12px">Not shared with anyone yet.</p>{/if}
      </div>
      <form class="addrow" onsubmit={(e) => { e.preventDefault(); addMember(); }}>
        {#if users.length}
          <select class="sel-f tall grow" bind:value={who} aria-label="A person"><option value="">Add a person…</option>{#each users.filter((u) => u.id !== session.user?.id && !members.some((m) => m.user === u.id)) as u (u.id)}<option value={u.id}>{u.display}</option>{/each}</select>
        {:else}
          <input class="inp grow" type="text" placeholder="Their name, as they sign in" aria-label="A person" bind:value={who} autocapitalize="none" spellcheck="false" />
        {/if}
        <select class="sel-f tall" bind:value={role} aria-label="Role"><option value="viewer">Viewer</option><option value="contributor">Contributor</option><option value="editor">Editor</option></select>
        <button class="btn sm" type="submit" disabled={!who.trim()}>Add</button>
      </form>
      {#if dirty}<div style="display: flex; justify-content: flex-end"><button class="btn sm pri" type="button" disabled={busy} onclick={saveMembers}>Save people</button></div>{/if}
    {/if}

    <span class="flabel" style="margin-top: 6px">Link</span>
    {#if url}
      <div class="once">
        <svg class="qr" viewBox="-2 -2 {(qr?.size || 21) + 4} {(qr?.size || 21) + 4}" role="img" aria-label="QR code of the link" shape-rendering="crispEdges"><path fill="#111113" d={qr?.d || ''} /></svg>
        <div style="flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 8px">
          <div class="note"><Icon name="alert" /><span>This is the only time the link is shown: copy it now. Make a new one later if it is lost.</span></div>
          <div class="secret"><span class="mono ell grow">{url}</span><button class="btn sm" type="button" onclick={copy}><Icon name="copy" size={14} />Copy</button></div>
        </div>
      </div>
    {/if}
    {#if linkShare?.link}
      <p class="hint" style="margin: 0">On{linkShare.link.expires ? ' until ' + shortDate(new Date(linkShare.link.expires)) : ', no expiry'}{linkShare.link.password ? ', with a password' : ''} · {n(linkShare.usage.views)} views, {n(linkShare.usage.downloads)} downloads.</p>
    {:else}
      <p class="hint" style="margin: 0">No link yet.</p>
    {/if}
    <div class="opts">
      <div class="field"><span class="flabel">Expires</span>
        <div class="seg" role="group" aria-label="Expires">
          {#if linkShare?.link?.expires}<button class:on={opts.keepExpiry} type="button" onclick={() => (opts.keepExpiry = true)}>{shortDate(new Date(linkShare.link.expires))}</button>{/if}
          {#each EXPIRES as x (x.id)}<button class:on={!opts.keepExpiry && opts.expires === x.id} type="button" onclick={() => { opts.keepExpiry = false; opts.expires = x.id; }}>{x.label}</button>{/each}
        </div>
      </div>
      <div class="field"><label for="sh-pw">Password {#if linkShare?.link?.password}<span class="t3" style="font-weight: 400">(set: type to change)</span>{/if}</label>
        <input id="sh-pw" class="inp" type="password" autocomplete="new-password" bind:value={opts.password} placeholder={linkShare?.link?.password ? '••••••' : 'None'} />
        {#if linkShare?.link?.password && !opts.password}<label class="check"><input type="checkbox" bind:checked={opts.clearPassword} />Remove the password</label>{/if}
      </div>
      <div class="field"><span class="flabel">Guests may</span>
        {#each ALLOWS as a (a.id)}<label class="check"><input type="checkbox" checked={opts.allow.includes(a.id)} onchange={() => toggleAllow(a.id)} />{a.label}</label>{/each}
      </div>
      <div class="field"><label for="sh-mp">Largest preview</label>
        <select id="sh-mp" class="sel-f tall" bind:value={opts.maxPreview}><option value={640}>640 px</option><option value={1280}>1280 px</option><option value={2560}>2560 px</option></select>
        <label for="sh-t" class="flabel" style="margin-top: 6px">Title on the page</label>
        <input id="sh-t" class="inp" type="text" bind:value={opts.title} placeholder={name} />
      </div>
    </div>
    {#if opts.allow.includes('originals')}<div class="note"><Icon name="alert" /><span>Originals carry their location and camera data: guests who download them get it too.</span></div>{/if}
    <div class="mfoot">
      {#if linkShare}
        <button class="btn ghost danger" type="button" style="margin-right: auto" disabled={busy} onclick={linkOff}>Turn the link off</button>
        <button class="btn" type="button" disabled={busy} title="A new address; the old one stops working" onclick={() => makeLink(true)}>New link</button>
        <button class="btn pri" type="button" disabled={busy} onclick={() => makeLink(false)}>Save the link</button>
      {:else}
        <button class="btn" type="button" onclick={onclose}>Done</button>
        <button class="btn pri" type="button" disabled={busy} onclick={() => makeLink(false)}><Icon name="link" size={14} />Make a link</button>
      {/if}
    </div>
  {/if}
</Modal>

<style>
  .addrow {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .opts {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px 16px;
  }
  .check {
    display: flex;
    gap: 8px;
    align-items: center;
    font-size: 12px;
    color: var(--text-2);
  }
  .check input {
    accent-color: var(--accent);
  }
  .once {
    display: flex;
    gap: 14px;
    align-items: center;
  }
  @media (max-width: 767px) {
    .opts {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>

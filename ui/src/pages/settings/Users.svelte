<script lang="ts">
  // Settings › Users (1.12.3): the people with an account, their role, quota and usage. An account is made with a
  // password, or as an invitation link the owner passes on (no email is sent). Removing someone hands their personal
  // library to someone chosen, or detaches it; nothing is deleted.
  import Icon from '../../components/Icon.svelte';
  import Avatar from '../../components/Avatar.svelte';
  import Modal from '../../components/Modal.svelte';
  import UsageBar from '../../components/UsageBar.svelte';
  import Sessions from '../../components/Sessions.svelte';
  import { api, type AdminUser, type Role } from '../../lib/api';
  import { ago, bytes, parseSize } from '../../lib/format';
  import { isOwner, session } from '../../lib/session.svelte';
  import { fail, toast } from '../../lib/toast.svelte';

  let users = $state<AdminUser[] | null>(null);
  let usage = $state<Record<string, number>>({});
  let error = $state<string | null>(null);

  async function load() {
    try {
      users = (await api.users()).items;
      error = null;
    } catch (e) {
      error = (e as Error).message;
    }
    api.usage().then((u) => (usage = Object.fromEntries(u.people.map((p) => [p.id, p.bytes]))), () => {});
  }
  void load();

  const roles: Role[] = ['member', 'admin'];
  const me = $derived(session.user?.id);
  const canEdit = (u: AdminUser) => u.role !== 'owner' && (isOwner() || u.role === 'member');

  // ---- make someone ----
  let make = $state<null | { name: string; display: string; role: Role; password: string; quota: string; busy: boolean; error: string }>(null);
  let invite = $state<null | { name: string; url: string }>(null);
  async function create(e: Event) {
    e.preventDefault();
    if (!make) return;
    make.busy = true;
    make.error = '';
    try {
      const q = make.quota.trim() ? parseSize(make.quota) : undefined;
      if (make.quota.trim() && q === null) throw new Error('A quota is a size, like 500 GB.');
      const r = await api.createUser({ name: make.name.trim(), display: make.display.trim() || undefined, role: make.role, password: make.password || undefined, ...(q ? { quota: q } : {}) });
      const nm = r.user.display;
      make = null;
      await load();
      if (r.invite) invite = { name: nm, url: location.origin + r.invite };
      else toast({ title: 'Made an account for ' + nm, message: 'They sign in with the name and password you chose.' });
    } catch (err) {
      if (make) {
        make.busy = false;
        make.error = (err as Error).message;
      }
    }
  }

  async function reinvite(u: AdminUser) {
    try {
      const r = await api.reinvite(u.id);
      invite = { name: u.display, url: location.origin + r.invite };
    } catch (e) {
      fail('Could not make an invitation', e);
    }
  }

  // ---- change someone ----
  let edit = $state<null | { u: AdminUser; display: string; role: Role; quota: string; busy: boolean; error: string }>(null);
  async function save(e: Event) {
    e.preventDefault();
    if (!edit) return;
    edit.busy = true;
    edit.error = '';
    try {
      const b: { display?: string; role?: Role; quota?: number | null } = {};
      if (edit.display.trim() && edit.display.trim() !== edit.u.display) b.display = edit.display.trim();
      if (edit.role !== edit.u.role) b.role = edit.role;
      const q = edit.quota.trim() ? parseSize(edit.quota) : null;
      if (edit.quota.trim() && q === null) throw new Error('A quota is a size, like 500 GB, or empty for none.');
      if (q !== (edit.u.quota ?? null)) b.quota = q;
      await api.updateUser(edit.u.id, b);
      edit = null;
      await load();
    } catch (err) {
      if (edit) {
        edit.busy = false;
        edit.error = (err as Error).message;
      }
    }
  }

  async function setDisabled(u: AdminUser, disabled: boolean) {
    try {
      await api.updateUser(u.id, { disabled });
      await load();
      toast({
        title: (disabled ? 'Disabled ' : 'Enabled ') + u.display,
        message: disabled ? 'They are signed out everywhere and cannot sign in; their keys stop.' : 'They can sign in again.',
        action: { label: 'Undo', run: async () => { await api.updateUser(u.id, { disabled: !disabled }).catch((e) => fail('Could not undo', e)); await load(); } },
      });
    } catch (e) {
      fail('Could not change ' + u.display, e);
    }
  }

  let removing = $state<null | { u: AdminUser; handTo: string; busy: boolean; error: string }>(null);
  async function remove() {
    if (!removing) return;
    removing.busy = true;
    try {
      const nm = removing.u.display;
      await api.removeUser(removing.u.id, removing.handTo || undefined);
      removing = null;
      await load();
      toast({ title: 'Removed ' + nm, message: 'Their albums and keys moved to the owner (keys disabled); their files stay.' });
    } catch (e) {
      if (removing) {
        removing.busy = false;
        removing.error = (e as Error).message;
      }
    }
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      toast({ kind: 'info', title: 'Copied the link' });
    } catch {
      fail('Could not copy', new Error('Select the link and copy it by hand.'));
    }
  }
</script>

<div style="display: flex; align-items: flex-start; gap: 12px">
  <div class="grow">
    <h1 class="h1">Users</h1>
    <p class="lead">The people with an account here. Each sees the libraries shared with everyone or with them, and their own personal library, made on their first upload. Quotas count what they own plus what they put into others’ libraries, not their trash.</p>
  </div>
  <button class="btn pri" type="button" onclick={() => (make = { name: '', display: '', role: 'member', password: '', quota: '', busy: false, error: '' })}><Icon name="plus" size={14} />Add a person</button>
</div>
{#if error}
  <div class="note err"><Icon name="alert" /><span>{error}</span></div>
{:else if !users}
  <span class="spinner"></span>
{:else}
  <div class="card tbl-box">
    <table class="tbl">
      <thead><tr><th>Person</th><th>Role</th><th class="hide-s" style="width: 30%">Storage</th><th class="hide-s">Since</th><th></th></tr></thead>
      <tbody>
        {#each users as u (u.id)}
          <tr>
            <td><div style="display: flex; gap: 10px; align-items: center"><Avatar name={u.display} size={24} /><div><div>{u.display}{u.id === me ? ' (you)' : ''}</div><div class="t3 mono" style="font-size: 11px">{u.name}</div></div></div></td>
            <td>{u.role}{#if u.disabled}<span class="pill err" style="margin-left: 6px">DISABLED</span>{:else if u.invited}<span class="pill warn" style="margin-left: 6px">INVITED</span>{/if}</td>
            <td class="hide-s"><UsageBar used={usage[u.id] || 0} quota={u.quota} compact /></td>
            <td class="t2 hide-s">{ago(u.created)}</td>
            <td class="acts">
              {#if canEdit(u)}
                <button class="btn sm ghost" type="button" onclick={() => (edit = { u, display: u.display, role: u.role, quota: u.quota ? bytes(u.quota) : '', busy: false, error: '' })}>Edit</button>
                {#if u.invited}<button class="btn sm ghost" type="button" onclick={() => reinvite(u)}>New link</button>{/if}
                <button class="btn sm ghost" type="button" onclick={() => setDisabled(u, !u.disabled)}>{u.disabled ? 'Enable' : 'Disable'}</button>
                <button class="btn sm ghost danger" type="button" onclick={() => (removing = { u, handTo: '', busy: false, error: '' })}>Remove</button>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}

{#if make}
  <Modal title="Add a person" onclose={() => (make = null)}>
    <form style="display: contents" onsubmit={create}>
      <div class="two">
        <div class="field"><label for="u-n">Name they sign in with</label><input id="u-n" class="inp" type="text" autocapitalize="none" spellcheck="false" bind:value={make.name} required /></div>
        <div class="field"><label for="u-d">Shown as</label><input id="u-d" class="inp" type="text" bind:value={make.display} placeholder={make.name} /></div>
        <div class="field"><label for="u-r">Role</label><select id="u-r" class="sel-f tall" bind:value={make.role}>{#each roles.filter((r) => r === 'member' || isOwner()) as r (r)}<option value={r}>{r === 'admin' ? 'Admin: manages libraries, keys, people' : 'Member'}</option>{/each}</select></div>
        <div class="field"><label for="u-q">Quota</label><input id="u-q" class="inp" type="text" bind:value={make.quota} placeholder="The default, or like 500 GB" /></div>
      </div>
      <div class="field"><label for="u-p">Password <span class="t3" style="font-weight: 400">(optional)</span></label><input id="u-p" class="inp" type="password" autocomplete="new-password" bind:value={make.password} placeholder="Leave empty for an invitation link" /></div>
      <p class="hint" style="margin: 0">Without a password you get a one-time link to pass on; they choose their password there.</p>
      {#if make.error}<div class="note err"><Icon name="alert" /><span>{make.error}</span></div>{/if}
      <div class="mfoot"><button class="btn" type="button" onclick={() => (make = null)}>Cancel</button><button class="btn pri" type="submit" disabled={make.busy || !make.name.trim() || (!!make.password && make.password.length < 10)}>{make.password ? 'Make the account' : 'Make an invitation'}</button></div>
    </form>
  </Modal>
{/if}

{#if invite}
  <Modal title="Invitation for {invite.name}" onclose={() => (invite = null)}>
    <div class="note"><Icon name="alert" /><span>Pass this link on yourself: it works once, until they choose a password. No email is sent.</span></div>
    <div class="secret"><span class="mono ell grow">{invite.url}</span><button class="btn sm" type="button" onclick={() => copy(invite!.url)}><Icon name="copy" size={14} />Copy</button></div>
    <div class="mfoot"><button class="btn pri" type="button" data-autofocus onclick={() => (invite = null)}>Done</button></div>
  </Modal>
{/if}

{#if edit}
  <Modal title={edit.u.display} onclose={() => (edit = null)}>
    <form style="display: contents" onsubmit={save}>
      <div class="field"><label for="e-d">Shown as</label><input id="e-d" class="inp" type="text" bind:value={edit.display} /></div>
      {#if isOwner()}
        <div class="field"><label for="e-r">Role</label><select id="e-r" class="sel-f tall" bind:value={edit.role}>{#each roles as r (r)}<option value={r}>{r}</option>{/each}</select></div>
      {/if}
      <div class="field"><label for="e-q">Quota</label><input id="e-q" class="inp" type="text" bind:value={edit.quota} placeholder="None" /></div>
      <UsageBar used={usage[edit.u.id] || 0} quota={parseSize(edit.quota)} />
      <span class="flabel">Signed in</span>
      <Sessions user={edit.u.id} />
      {#if edit.error}<div class="note err"><Icon name="alert" /><span>{edit.error}</span></div>{/if}
      <div class="mfoot"><button class="btn" type="button" onclick={() => (edit = null)}>Cancel</button><button class="btn pri" type="submit" disabled={edit.busy}>Save</button></div>
    </form>
  </Modal>
{/if}

{#if removing}
  <Modal title="Remove {removing.u.display}?" onclose={() => (removing = null)}>
    <p class="hint" style="margin: 0">Their account goes. Their personal library is handed to someone, or detached (its files stay on disk); their albums and keys move to the owner, the keys disabled. Nothing is deleted.</p>
    <div class="field"><label for="r-h">Their personal library goes to</label>
      <select id="r-h" class="sel-f tall" bind:value={removing.handTo}>
        <option value="">Nobody: detach it</option>
        {#each (users || []).filter((x) => x.id !== removing!.u.id && !x.disabled) as x (x.id)}<option value={x.id}>{x.display}</option>{/each}
      </select>
    </div>
    {#if removing.error}<div class="note err"><Icon name="alert" /><span>{removing.error}</span></div>{/if}
    <div class="mfoot"><button class="btn" type="button" data-autofocus onclick={() => (removing = null)}>Keep them</button><button class="btn pri" type="button" disabled={removing.busy} onclick={remove}>Remove</button></div>
  </Modal>
{/if}

<style>
  .two {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }
  @media (max-width: 767px) {
    .two {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>

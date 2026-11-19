<script lang="ts">
  // Settings › Account: who is signed in, the accent (kept on this device until the server keeps it per person),
  // signing out. Passwords, passkeys and sessions come with the account API.
  import Icon from '../../components/Icon.svelte';
  import Avatar from '../../components/Avatar.svelte';
  import { ACCENTS, saveAccent, savedAccent } from '../../lib/accent';
  import { navigate } from '../../lib/router.svelte';
  import { session, signOut } from '../../lib/session.svelte';

  let accent = $state(savedAccent());
  const plain = location.protocol === 'http:';

  function pick(id: string) {
    accent = id;
    saveAccent(id);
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
<p class="lead">You, on this server. Your accent colour is kept on this device for now; it follows you to every device once the server keeps it.</p>

<div class="card">
  <div class="srow">
    <div style="display: flex; gap: 12px; align-items: center">
      <Avatar name={session.user?.display || '?'} size={36} />
      <div><div class="lbl">{session.user?.display}</div><div class="hint">Signs in as <span class="mono">{session.user?.name}</span> · {roles[session.user?.role || 'member']}</div></div>
    </div>
    <button class="btn" type="button" onclick={out}><Icon name="logout" size={14} />Sign out</button>
  </div>
  {#if plain}
    <div class="srow">
      <div><div class="lbl"><Icon name="lock" size={14} />This connection is not encrypted</div><div class="hint">Signing in here sends your password as plain text. A certificate in wirephoto.toml, or a proxy with TLS in front, fixes it.</div></div>
    </div>
  {/if}
</div>

<h2 class="h2">Appearance <span class="t3" style="font-weight: 400; font-size: 12px">· on this device</span></h2>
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

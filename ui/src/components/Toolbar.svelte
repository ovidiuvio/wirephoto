<script lang="ts">
  import Icon from './Icon.svelte';
  import Ring from './Ring.svelte';
  import Avatar from './Avatar.svelte';
  import { isAdmin, session, signOut, writable } from '../lib/session.svelte';
  import { backgroundWork, status } from '../lib/status.svelte';
  import { ui } from '../lib/ui.svelte';
  import { summary } from '../lib/transfers.svelte';
  import { navigate } from '../lib/router.svelte';

  const work = $derived(isAdmin() ? backgroundWork(status.server) : null);
  const problems = $derived(isAdmin() ? (status.server?.problems || []).filter((p) => p.level === 'ERROR' || p.level === 'WARN').length : 0);
  const t = $derived(summary());
  const isMac = typeof navigator !== 'undefined' && /Mac|iP(hone|ad)/.test(navigator.platform);

  let menu: HTMLDivElement | undefined = $state();

  function onDocDown(e: MouseEvent) {
    if (ui.accountMenu && menu && !menu.contains(e.target as Node)) ui.accountMenu = false;
  }

  async function out() {
    ui.accountMenu = false;
    await signOut();
    navigate('/login', { replace: true });
  }
</script>

<svelte:document onmousedown={onDocDown} />

<header class="tb">
  <a class="tb-brand" href="/photos" aria-label="wirephoto: Photos"><div class="mark"><Icon name="mark" size={20} /></div></a>
  <span class="tb-name">{session.state?.name && session.state.name !== 'wirephoto' ? session.state.name : 'wirephoto'}</span>
  <button class="tb-search" type="button" aria-label="Search photos, albums and settings" onclick={() => (ui.palette = true)}>
    <Icon name="search" size={14} />
    <span class="grow" style="text-align: left">Search photos, albums, settings…</span>
    <span class="kbd">{isMac ? '⌘K' : 'Ctrl K'}</span>
  </button>
  <div class="tb-right">
    {#if writable().length}
      <button class="chip upload-chip" type="button" onclick={() => (ui.upload = { files: [], folder: ui.uploadFolder, album: ui.uploadAlbum })}><Icon name="upload" size={14} />Upload</button>
    {/if}
    {#if t.running || t.failed || t.interrupted}
      <button class="tile hide-s" type="button" class:on={ui.drawer} aria-label={t.running ? `Uploads: ${t.files - t.filesDone} to go` : 'Uploads that need you'} data-tip="Transfers" onclick={() => (ui.drawer = !ui.drawer)}>
        <Icon name="upload" size={20} duo />
        {#if t.running}<span class="badge">{t.files - t.filesDone}</span>{:else}<span class="dot"></span>{/if}
      </button>
    {/if}
    {#if work}
      <a class="tile hide-s" href="/overview" aria-label="Background work: {work.label}" data-tip={work.label}><Ring pct={work.pct} /></a>
    {/if}
    {#if isAdmin() && problems}
      <a class="tile hide-s" href="/overview#problems" aria-label="Problems: {problems}" data-tip="{problems} {problems === 1 ? 'problem' : 'problems'}"><Icon name="bell" size={20} /><span class="dot"></span></a>
    {/if}
    <div bind:this={menu} style="position: relative">
      <button class="tile" type="button" aria-label="Account: {session.user?.display}" aria-haspopup="menu" aria-expanded={ui.accountMenu} onclick={() => (ui.accountMenu = !ui.accountMenu)}>
        <Avatar name={session.user?.display || session.user?.name || '?'} />
      </button>
      {#if ui.accountMenu}
        <div class="menu" role="menu" style="right: 8px; top: 44px">
          <div class="mhead">
            <Avatar name={session.user?.display || '?'} size={32} />
            <div class="grow"><b class="ell">{session.user?.display}</b><span class="ell">{session.user?.name} · {session.user?.role}</span></div>
          </div>
          <a class="mi" role="menuitem" href="/settings/account" onclick={() => (ui.accountMenu = false)}><Icon name="user" />Account and appearance</a>
          <a class="mi" role="menuitem" href="/settings/keys" onclick={() => (ui.accountMenu = false)}><Icon name="key" />Keys</a>
          <a class="mi" role="menuitem" href="/trash" onclick={() => (ui.accountMenu = false)}><Icon name="trash" />Trash</a>
          <div class="msep"></div>
          <button class="mi" role="menuitem" type="button" onclick={out}><Icon name="logout" />Sign out</button>
        </div>
      {/if}
    </div>
  </div>
</header>

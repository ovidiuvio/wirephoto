<script lang="ts">
  // The shell (docs/proposal-ui.md 1.2): toolbar, rail, panel, the screen, bottom bar; the changes stream, drop
  // anywhere, the transfers drawer, the upload dialog and the command palette.
  import { onMount } from 'svelte';
  import Toolbar from './Toolbar.svelte';
  import Rail from './Rail.svelte';
  import LibraryPanel from './LibraryPanel.svelte';
  import BottomBar from './BottomBar.svelte';
  import Palette from './Palette.svelte';
  import UploadDialog from './UploadDialog.svelte';
  import TransfersDrawer from './TransfersDrawer.svelte';
  import Icon from './Icon.svelte';
  import Photos from '../pages/Photos.svelte';
  import Folders from '../pages/Folders.svelte';
  import Viewer from '../pages/Viewer.svelte';
  import Trash from '../pages/Trash.svelte';
  import { navigate, router } from '../lib/router.svelte';
  import { isAdmin, session } from '../lib/session.svelte';
  import { startChanges, stopChanges } from '../lib/changes.svelte';
  import { startStatus, stopStatus } from '../lib/status.svelte';
  import { ui } from '../lib/ui.svelte';
  import { readDrop } from '../lib/upload/files';
  import { writable } from '../lib/session.svelte';
  import { restoreTransfers } from '../lib/transfers.svelte';
  import { saveAccent } from '../lib/accent';

  onMount(() => {
    startChanges();
    startStatus();
    restoreTransfers();
    return () => {
      stopChanges();
      stopStatus();
    };
  });

  // The accent kept on the server follows the person to this device.
  $effect(() => {
    const a = session.user?.accent;
    if (a) saveAccent(a);
  });

  const viewing = $derived(router.route.parts[0] === 'photo');
  const screen = $derived(router.page.parts[0] || 'photos');
  const hasPanel = $derived(screen === 'photos' || screen === 'folders');

  // Pages for some people and some moments only: loaded when first opened.
  const lazy: Record<string, () => Promise<{ default: import('svelte').Component<any> }>> = {
    albums: () => import('../pages/Albums.svelte'),
    shared: () => import('../pages/Shared.svelte'),
    search: () => import('../pages/Search.svelte'),
    keywords: () => import('../pages/Keywords.svelte'),
    duplicates: () => import('../pages/Duplicates.svelte'),
    overview: () => import('../pages/Overview.svelte'),
    activity: () => import('../pages/Activity.svelte'),
    settings: () => import('../pages/Settings.svelte'),
  };

  // Drop anywhere: files and folders into what is shown (1.9).
  let dragging = $state(0);
  const canUpload = $derived(writable().length > 0);
  function isFiles(e: DragEvent) {
    return !!e.dataTransfer && [...e.dataTransfer.types].includes('Files');
  }
  function dragenter(e: DragEvent) {
    if (!isFiles(e) || !canUpload || ui.upload) return;
    e.preventDefault();
    dragging++;
  }
  function dragleave(e: DragEvent) {
    if (!isFiles(e)) return;
    dragging = Math.max(0, dragging - 1);
  }
  function dragover(e: DragEvent) {
    if (!isFiles(e) || !canUpload) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = ui.upload ? 'none' : 'copy';
  }
  async function drop(e: DragEvent) {
    if (!isFiles(e) || !canUpload) return;
    e.preventDefault();
    dragging = 0;
    if (ui.upload || !e.dataTransfer) return;
    const files = await readDrop(e.dataTransfer);
    if (files.length) ui.upload = { files, folder: ui.uploadFolder, album: ui.uploadAlbum };
  }

  function key(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    const typing = t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable);
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      ui.palette = !ui.palette;
      return;
    }
    if (typing) return;
    if (e.key === '/' && !e.metaKey && !e.ctrlKey) {
      e.preventDefault();
      ui.palette = true;
    }
  }

  // A page that is not there: back to Photos.
  $effect(() => {
    // /login and /setup are App's to leave (it knows where the person was going).
    if (screen === 'login' || screen === 'setup') return;
    const known = ['photos', 'folders', 'trash', 'settings', 'overview', 'activity', 'albums', 'search', 'keywords', 'duplicates', 'shared'];
    if (!known.includes(screen)) navigate('/photos', { replace: true });
    else if ((screen === 'overview' || screen === 'activity') && !isAdmin()) navigate('/photos', { replace: true });
  });
</script>

<svelte:window onkeydown={key} ondragenter={dragenter} ondragleave={dragleave} ondragover={dragover} ondrop={drop} />

<div class="shell" inert={viewing} aria-hidden={viewing}>
    <Toolbar />
    <div class="app">
      <Rail {screen} />
      {#if hasPanel}
        <aside class="panel" class:closed={!ui.panel} aria-label="Library" aria-hidden={!ui.panel}>
          <div class="panel-in"><LibraryPanel mode={screen === 'folders' ? 'folders' : 'photos'} /></div>
        </aside>
      {/if}
      <main class="main">
        {#if screen === 'photos'}
          <Photos />
        {:else if screen === 'folders'}
          <Folders id={router.page.parts[1] || null} />
        {:else if screen === 'trash'}
          <Trash />
        {:else if lazy[screen]}
          {#await lazy[screen]()}
            <div class="empty"><span class="spinner"></span></div>
          {:then m}
            <m.default />
          {:catch err}
            <div class="empty"><Icon name="alert" />This page could not be loaded: {err.message}. Reload to try again.</div>
          {/await}
        {/if}
        {#if ui.drawer}<TransfersDrawer />{/if}
        <BottomBar {screen} />
      </main>
    </div>
</div>
{#if viewing}
  <div class="viewer-layer"><Viewer id={router.route.parts[1] || ''} /></div>
{/if}

{#if ui.palette}<Palette />{/if}
{#if ui.dialog}
  {#await import('./OrganiseDialogs.svelte') then m}<m.default />{/await}
{/if}
{#if ui.upload}<UploadDialog />{/if}
{#if dragging > 0 && session.user}
  <div class="dropzone">
    <div class="start"><Icon name="upload" size={20} /><div><b>Drop to upload</b><span>You choose where they go next.</span></div></div>
  </div>
{/if}

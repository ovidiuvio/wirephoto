<script lang="ts">
  // The command palette (⌘K / Ctrl K, 1.2): for now the jumps (screens, settings, libraries, actions). Searching photos
  // joins it when the server can search.
  import Icon from './Icon.svelte';
  import type { IconName } from '../lib/icons';
  import { navigate } from '../lib/router.svelte';
  import { isAdmin, session, writable } from '../lib/session.svelte';
  import { ui } from '../lib/ui.svelte';

  interface Item {
    label: string;
    sub: string;
    icon: IconName;
    run: () => void;
  }

  let q = $state('');
  let at = $state(0);
  let input: HTMLInputElement | undefined = $state();

  const go = (to: string) => () => navigate(to);

  const all = $derived<Item[]>([
    { label: 'Photos', sub: 'Everything, newest first', icon: 'photos', run: go('/photos') },
    { label: 'Folders', sub: 'The libraries as they are on disk', icon: 'folder', run: go('/folders') },
    { label: 'Trash', sub: 'Restore what was deleted', icon: 'trash', run: go('/trash') },
    ...(writable().length ? [{ label: 'Upload photos', sub: 'Files or a folder from this device', icon: 'upload' as IconName, run: () => (ui.upload = { files: [], folder: ui.uploadFolder }) }] : []),
    { label: 'Account and appearance', sub: 'Settings › Account · accent colour, sign out', icon: 'user', run: go('/settings/account') },
    { label: 'Keys', sub: 'Settings › Keys · connect lith, lithmakase, scripts', icon: 'key', run: go('/settings/keys') },
    { label: 'Create key for lith', sub: 'Settings › Keys', icon: 'sliders', run: go('/settings/keys?new=lith') },
    { label: 'Libraries', sub: 'Settings › Libraries', icon: 'server', run: go('/settings/libraries') },
    ...(isAdmin()
      ? [
          { label: 'Server overview', sub: 'Background work, caches, decoding, problems', icon: 'pulse' as IconName, run: go('/overview') },
          { label: 'Activity', sub: 'The audit trail', icon: 'activity' as IconName, run: go('/activity') },
          { label: 'Users', sub: 'Settings › Users', icon: 'people' as IconName, run: go('/settings/users') },
        ]
      : []),
    ...session.libraries.map((l) => ({ label: l.name, sub: 'Library · timeline', icon: 'server' as IconName, run: go('/photos?scope=library:' + encodeURIComponent(l.id)) })),
    ...session.libraries.map((l) => ({ label: l.name, sub: 'Library · folders', icon: 'folder' as IconName, run: go('/folders/' + encodeURIComponent(l.root)) })),
  ]);

  const shown = $derived.by(() => {
    const t = q.trim().toLowerCase();
    if (!t) return all.slice(0, 9);
    return all.filter((i) => (i.label + ' ' + i.sub).toLowerCase().includes(t)).slice(0, 12);
  });

  $effect(() => {
    void shown;
    at = 0;
  });

  $effect(() => {
    input?.focus();
  });

  function close() {
    ui.palette = false;
  }

  function pick(i: Item) {
    close();
    i.run();
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      at = Math.min(shown.length - 1, at + 1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      at = Math.max(0, at - 1);
    } else if (e.key === 'Enter' && shown[at]) {
      e.preventDefault();
      pick(shown[at]);
    }
  }
</script>

<div class="ov" role="presentation" style="align-items: flex-start; padding-top: 12vh" onmousedown={(e) => { if (e.target === e.currentTarget) close(); }}>
  <div class="modal pal" role="dialog" aria-modal="true" aria-label="Search and jump" style="width: 560px">
    <div class="pal-in">
      <Icon name="search" />
      <input bind:this={input} bind:value={q} class="grow" type="text" placeholder="Jump to a screen, a setting, a library…" aria-label="Search" role="combobox" aria-expanded="true" aria-controls="pal-list" aria-activedescendant={shown[at] ? 'pal-' + at : undefined} onkeydown={key} />
      <span class="kbd">Esc</span>
    </div>
    <div class="pal-list" id="pal-list" role="listbox">
      {#each shown as i, k (i.label + i.sub)}
        <button id="pal-{k}" class="preset" class:on={k === at} type="button" role="option" aria-selected={k === at} onmouseenter={() => (at = k)} onclick={() => pick(i)}>
          <span class="pt"><Icon name={i.icon} /></span><b>{i.label}</b><span class="sub">{i.sub}</span>
        </button>
      {/each}
      {#if !shown.length}<p class="hint" style="padding: 12px">Nothing by that name. Searching photos comes with the server’s search.</p>{/if}
    </div>
  </div>
</div>

<style>
  .pal-in {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 14px 16px;
    border-bottom: 1px solid var(--border);
    color: var(--text-2);
  }
  .pal-in input {
    border: 0;
    background: none;
    outline: none;
    font-size: 14px;
    color: var(--text-1);
  }
  .pal-in input:focus-visible {
    box-shadow: none;
  }
  .pal-list {
    padding: 6px;
    max-height: 60vh;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
</style>

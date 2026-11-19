<script lang="ts">
  // The command palette (⌘K / Ctrl K, 1.2): for now the jumps (screens, settings, libraries, actions). Searching photos
  // joins it when the server can search.
  import Icon from './Icon.svelte';
  import type { IconName } from '../lib/icons';
  import { navigate } from '../lib/router.svelte';
  import { feature, isAdmin, session, writable } from '../lib/session.svelte';
  import { api, type Suggestion } from '../lib/api';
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
    ...(feature('collections') ? [{ label: 'Albums', sub: 'Albums, smart albums and sets', icon: 'albums' as IconName, run: go('/albums') }] : []),
    ...(feature('annotations') ? [
      { label: 'Favourites', sub: 'The photos you marked with a heart', icon: 'heart' as IconName, run: go('/photos?favourite=true') },
      { label: 'Keywords', sub: 'The keyword tree', icon: 'tag' as IconName, run: go('/keywords') },
    ] : []),
    { label: 'Duplicates', sub: 'Files with the same bytes', icon: 'dup', run: go('/duplicates') },
    ...(feature('shares') ? [{ label: 'Shared', sub: 'Shared with me, shared by me', icon: 'people' as IconName, run: go('/shared') }] : []),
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

  // Suggestions from the server (albums, folders, keywords, dates) while typing, and the search itself.
  let suggestions = $state<Suggestion[]>([]);
  let timer = 0;
  let ctl: AbortController | null = null;
  $effect(() => {
    const t = q.trim();
    clearTimeout(timer);
    ctl?.abort();
    if (!t || !feature('search')) {
      suggestions = [];
      return;
    }
    timer = window.setTimeout(() => {
      ctl = new AbortController();
      api.suggest(t, ctl.signal).then((r) => (suggestions = r.items), () => {});
    }, 150);
  });

  const ICONS: Record<string, IconName> = { album: 'albums', smart: 'smart', set: 'folder', folder: 'folder', keyword: 'tag', date: 'calendar' };
  function suggestionItem(sg: Suggestion): Item {
    const to =
      sg.type === 'album' || sg.type === 'smart' ? '/albums/' + sg.id
      : sg.type === 'set' ? '/albums?set=' + sg.id
      : sg.type === 'folder' ? '/folders/' + sg.id
      : '/search?q=' + encodeURIComponent(sg.query);
    const sub =
      sg.type === 'folder' ? 'Folder · ' + (session.libraries.find((l) => l.id === sg.library)?.name || '') + (sg.path || '')
      : sg.type === 'keyword' ? 'Keyword' + (sg.count ? ' · ' + sg.count + ' photos' : '')
      : sg.type === 'date' ? 'Photos taken then'
      : sg.type === 'smart' ? 'Smart album' : sg.type === 'set' ? 'Set of albums' : 'Album';
    return { label: sg.name, sub, icon: ICONS[sg.type] || 'search', run: go(to) };
  }

  const shown = $derived.by(() => {
    const t = q.trim().toLowerCase();
    if (!t) return all.slice(0, 9);
    const jumps = all.filter((i) => (i.label + ' ' + i.sub).toLowerCase().includes(t)).slice(0, 6);
    const search: Item[] = feature('search') ? [{ label: 'Search for “' + q.trim() + '”', sub: 'Photos by name, path, rating, keyword…', icon: 'search', run: go('/search?q=' + encodeURIComponent(q.trim())) }] : [];
    return [...search, ...suggestions.slice(0, 10).map(suggestionItem), ...jumps];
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
      <input bind:this={input} bind:value={q} class="grow" type="text" placeholder="Search photos, albums, folders, keywords, settings…" aria-label="Search" role="combobox" aria-expanded="true" aria-controls="pal-list" aria-activedescendant={shown[at] ? 'pal-' + at : undefined} onkeydown={key} />
      <span class="kbd">Esc</span>
    </div>
    <div class="pal-list" id="pal-list" role="listbox">
      {#each shown as i, k (i.label + i.sub)}
        <button id="pal-{k}" class="preset" class:on={k === at} type="button" role="option" aria-selected={k === at} onmouseenter={() => (at = k)} onclick={() => pick(i)}>
          <span class="pt"><Icon name={i.icon} /></span><b>{i.label}</b><span class="sub">{i.sub}</span>
        </button>
      {/each}
      {#if !shown.length}<p class="hint" style="padding: 12px">Nothing by that name.</p>{/if}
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

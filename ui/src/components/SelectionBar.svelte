<script lang="ts">
  // The selection bar (1.3): replaces the bar while photos are selected. Every action works on the whole selection,
  // says what happened and offers the undo. In an album, Remove from album replaces Move to trash: nothing is ever
  // trashed from inside an album.
  import Icon from './Icon.svelte';
  import Popover from './Popover.svelte';
  import Stars from './Stars.svelte';
  import { clear, selection } from '../lib/selection.svelte';
  import { download, trash } from '../lib/actions';
  import { n, plural } from '../lib/format';
  import { router } from '../lib/router.svelte';
  import { api, type Collection, type Entry } from '../lib/api';
  import { annotate, keyChange, LABELS, typing } from '../lib/organise.svelte';
  import { feature } from '../lib/session.svelte';
  import { ui } from '../lib/ui.svelte';
  import { fail, toast } from '../lib/toast.svelte';

  let {
    ongone,
    onundo,
    album = null,
    onremoved,
    oncover,
    onmoved,
  }: {
    ongone?: (ids: Set<string>) => void;
    onundo?: (back: Entry[]) => void;
    album?: Collection | null;
    onremoved?: (ids: string[], undo: boolean) => void;
    oncover?: (c: Collection) => void;
    /** Moved to another folder (or back, by Undo). */
    onmoved?: (ids: Set<string>, undo: boolean) => void;
  } = $props();

  const list = $derived([...selection.values()]);
  const organise = $derived(feature('collections'));
  const annotations = $derived(feature('annotations'));
  const editAlbum = $derived(!!album && album.kind === 'album' && album.access === 'edit');
  const rating = $derived(list.length && list.every((e) => e.annotations?.rating === list[0].annotations?.rating) ? list[0].annotations?.rating || 0 : 0);
  const fav = $derived(list.length > 0 && list.every((e) => e.annotations?.favourite));

  async function toTrash() {
    await trash(
      list,
      (gone) => {
        for (const id of gone) selection.delete(id);
        ongone?.(gone);
      },
      onundo,
    );
  }

  async function removeFromAlbum() {
    if (!album) return;
    const a = album;
    const ids = list.map((e) => e.id);
    try {
      const r = await api.removeItems(a.id, ids);
      clear();
      onremoved?.(ids, false);
      toast({
        title: 'Removed ' + plural(r.removed, 'photo') + ' from ' + a.name,
        message: 'The files and their other albums are untouched.',
        action: {
          label: 'Undo',
          run: async () => {
            try {
              await api.addItems(a.id, ids);
              onremoved?.(ids, true);
            } catch (e) {
              fail('Could not undo', e);
            }
          },
        },
      });
    } catch (e) {
      fail('Could not remove from ' + a.name, e);
    }
  }

  async function setCover() {
    if (!album || list.length !== 1) return;
    try {
      const c = await api.updateCollection(album.id, { cover: list[0].id });
      oncover?.(c);
      toast({ title: 'Cover of ' + album.name, message: list[0].name });
    } catch (e) {
      fail('Could not set the cover', e);
    }
  }

  const open = (kind: 'albums' | 'new-album' | 'keywords') => (ui.dialog = { kind, entries: list });

  function key(e: KeyboardEvent) {
    if (router.route.parts[0] === 'photo' || !selection.size || typing(e) || document.querySelector('.ov')) return;
    if (e.key === 'Escape') {
      clear();
      e.preventDefault();
      return;
    }
    if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      if (editAlbum) void removeFromAlbum();
      else if (!album) void toTrash();
      return;
    }
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (organise && e.key.toLowerCase() === 'a') {
      e.preventDefault();
      open(e.shiftKey ? 'new-album' : 'albums');
      return;
    }
    if (annotations && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      open('keywords');
      return;
    }
    if (!annotations) return;
    const set = keyChange(e, list);
    if (set) {
      e.preventDefault();
      void annotate(list, set);
    }
  }
</script>

<svelte:window onkeydown={key} />

<div class="bar selbar" role="toolbar" aria-label="Selection">
  <button class="ibtn" type="button" aria-label="Clear the selection (Esc)" onclick={clear}><Icon name="x" /></button>
  <span class="ttl num" style="white-space: nowrap">{n(selection.size)} selected</span>
  <span class="grow"></span>
  {#if organise}
    <button class="btn sm pri" type="button" title="Add to album (A)" onclick={() => open('albums')}><Icon name="albums" size={14} /><span class="hide-m">Add to album</span></button>
    <button class="btn sm hide-s" type="button" title="New album from the selection (Shift A)" onclick={() => open('new-album')}><Icon name="plus" size={14} /><span class="hide-m">New album</span></button>
  {/if}
  {#if annotations}
    <Popover width={200}>
      {#snippet button({ toggle, open })}
        <button class="btn sm" class:on={open} type="button" title="Rate (0–5)" aria-haspopup="menu" aria-expanded={open} onclick={toggle}><Icon name="star" size={14} /><span class="hide-m">Rate</span></button>
      {/snippet}
      {#snippet children({ close })}
        <div style="padding: 6px 8px"><Stars value={rating} size={16} onset={(v) => { close(); void annotate(list, { rating: v }); }} /></div>
        <div class="msep"></div>
        <button class="mi" type="button" role="menuitem" onclick={() => { close(); void annotate(list, { flag: 1 }); }}><Icon name="flag" />Pick <span class="t3 grow" style="text-align: right">P</span></button>
        <button class="mi" type="button" role="menuitem" onclick={() => { close(); void annotate(list, { flag: -1 }); }}><Icon name="xCircle" />Reject <span class="t3 grow" style="text-align: right">X</span></button>
        <button class="mi" type="button" role="menuitem" onclick={() => { close(); void annotate(list, { flag: 0 }); }}><Icon name="minus" />Unflag <span class="t3 grow" style="text-align: right">U</span></button>
        <div class="msep"></div>
        {#each LABELS as l (l.id)}
          <button class="mi" type="button" role="menuitem" onclick={() => { close(); void annotate(list, { label: l.id }); }}><span class="ldot" style:background={l.color}></span>{l.name}<span class="t3 grow" style="text-align: right">{l.key}</span></button>
        {/each}
        <button class="mi" type="button" role="menuitem" onclick={() => { close(); void annotate(list, { label: null }); }}><span class="ldot" style="background: none; box-shadow: inset 0 0 0 1px var(--text-3)"></span>No label</button>
      {/snippet}
    </Popover>
    <button class="btn sm hide-s" type="button" title="Keywords (K)" onclick={() => open('keywords')}><Icon name="tag" size={14} /><span class="hide-m">Keywords</span></button>
    <button class="ibtn" class:fav type="button" aria-label={fav ? 'Remove from favourites (H)' : 'Favourite (H)'} title="Favourite (H)" onclick={() => annotate(list, { favourite: !fav })}><Icon name="heart" duo={fav} fill={fav} /></button>
  {/if}
  {#if editAlbum}
    {#if list.length === 1}<button class="btn sm ghost hide-s" type="button" title="Set as the album's cover" onclick={setCover}><Icon name="photos" size={14} /><span class="hide-m">Set as cover</span></button>{/if}
    <button class="btn sm ghost" type="button" title="Remove from {album?.name} (Delete); the files stay" onclick={removeFromAlbum}><Icon name="minus" size={14} /><span class="hide-m">Remove from album</span></button>
  {/if}
  <button class="ibtn hide-s" type="button" aria-label="Move or copy to a folder" title="Move to… / Copy to…" onclick={() => (ui.dialog = { kind: 'move', entries: list, moved: onmoved })}><Icon name="folder" /></button>
  <button class="ibtn hide-s" type="button" aria-label="Download" title="Download" onclick={() => download(list)}><Icon name="download" /></button>
  {#if !album}
    <button class="btn sm ghost danger" type="button" aria-label="Move to trash (Delete)" title="Move to trash (Delete)" onclick={toTrash}><Icon name="trash" size={14} /></button>
  {/if}
</div>

<style>
  .ldot {
    width: 10px;
    height: 10px;
    border-radius: 5px;
    flex: none;
  }
  .fav {
    color: #ff6b8a;
  }
  .btn.on {
    color: var(--text-1);
    background: rgba(255, 255, 255, 0.06);
  }
  @media (max-width: 1180px) {
    .hide-m {
      display: none;
    }
  }
</style>

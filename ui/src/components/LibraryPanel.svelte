<script lang="ts">
  // The panel beside Photos and Folders (1.2): My library (the person's private libraries) and Shared (the rest,
  // each with its owner), their folder trees. On Photos a row narrows the timeline to it; on Folders it opens it.
  import Icon from './Icon.svelte';
  import TreeNode from './TreeNode.svelte';
  import Avatar from './Avatar.svelte';
  import type { Entry, Library } from '../lib/api';
  import { router } from '../lib/router.svelte';
  import { feature, isMine, session } from '../lib/session.svelte';
  import { api, type Collection } from '../lib/api';
  import { compact } from '../lib/format';
  import { onCollection } from '../lib/changes.svelte';
  import { children, open, toggleOpen, wireTree } from '../lib/tree.svelte';

  let { mode }: { mode: 'photos' | 'folders' } = $props();
  wireTree();

  const mine = $derived(session.libraries.filter((l) => !l.virtual && isMine(l)));
  const others = $derived(session.libraries.filter((l) => !l.virtual && !isMine(l)));

  // The albums, newest used first (the first few; all of them on the Albums page).
  let albums = $state<Collection[] | null>(null);
  const loadAlbums = () => api.collections().then((r) => (albums = r.items.filter((c) => c.kind !== 'set').sort((a, b) => (a.updated < b.updated ? 1 : -1))), () => (albums = []));
  if (feature('collections')) void loadAlbums();
  let again = 0;
  $effect(() => onCollection(() => {
    clearTimeout(again);
    again = window.setTimeout(loadAlbums, 500);
  }));

  const scope = $derived(router.page.query.get('scope') || '');
  const selected = $derived(
    mode === 'folders'
      ? router.page.parts[1] || null
      : scope.startsWith('folder:')
        ? scope.slice(7)
        : scope.startsWith('library:')
          ? (session.libraries.find((l) => l.id === scope.slice(8))?.root ?? null)
          : null,
  );

  function hrefFolder(e: Entry) {
    return mode === 'folders' ? '/folders/' + encodeURIComponent(e.id) : '/photos?scope=folder:' + encodeURIComponent(e.id);
  }
  function hrefLib(l: Library) {
    return mode === 'folders' ? '/folders/' + encodeURIComponent(l.root) : '/photos?scope=library:' + encodeURIComponent(l.id);
  }

  function dot(l: Library) {
    if (l.offline) return { cls: 'off', title: l.name + ' is offline: ' + l.offline };
    if (l.indexing) return { cls: 'warn', title: 'Being read: ' + l.indexing.done + ' of ' + l.indexing.total };
    return { cls: '', title: (l.watch === 'live' ? 'Online, watching for changes' : 'Online, polling for changes') };
  }

  const me = $derived(session.user?.id);
</script>

{#snippet lib(l: Library)}
  {@const d = dot(l)}
  {@const kids = children.get(l.root)}
  <div class="row root" class:sel={selected === l.root}>
    <button class="chev" type="button" tabindex="-1" aria-label={open.has(l.root) ? 'Close' : 'Open'} onclick={(e) => { e.preventDefault(); e.stopPropagation(); toggleOpen(l.root); }}>
      <Icon name={open.has(l.root) ? 'chevD' : 'chevR'} size={12} />
    </button>
    <a class="rlink" href={hrefLib(l)} title={l.name} aria-current={selected === l.root ? 'page' : undefined}>
    <Icon name={isMine(l) ? 'lock' : 'server'} />
    <span class="ell">{l.name}</span>
    {#if l.readOnly}<span class="pill" style="height: 16px">READ-ONLY</span>{/if}
    {#if l.visibility === 'private'}<span class="pill" style="height: 16px">PRIVATE</span>{/if}
    {#if l.owner && l.owner.id !== me}<span title="Shared with you by {l.owner.name}"><Avatar name={l.owner.name} size={16} /></span>{/if}
    <span class="state-dot {d.cls}" title={d.title} style="margin-left: auto"></span>
    </a>
  </div>
  {#if open.has(l.root)}
    {#if kids === 'loading'}
      <div class="row" style="padding-left: 32px"><span class="t3">Reading…</span></div>
    {:else if kids === 'error'}
      <div class="row" style="padding-left: 32px"><span class="err-text">Could not be read</span></div>
    {:else if Array.isArray(kids)}
      {#each kids as k (k.id)}<TreeNode entry={k} depth={1} {selected} href={hrefFolder} />{/each}
      {#if !kids.length}<div class="row" style="padding-left: 32px"><span class="t3">No folders</span></div>{/if}
    {/if}
  {/if}
{/snippet}

<div class="mod-h"><span class="ttl">{mode === 'folders' ? 'Folders' : 'Library'}</span></div>
{#if mine.length}
  <section class="sec">
    <div class="sec-h"><Icon name="lock" size={14} /><span class="ttl">My library</span></div>
    <div class="sec-b">{#each mine as l (l.id)}{@render lib(l)}{/each}</div>
  </section>
{/if}
{#if others.length || !mine.length}
<section class="sec">
  <div class="sec-h"><Icon name="server" size={14} /><span class="ttl">{mine.length ? 'Shared' : 'Libraries'}</span></div>
  <div class="sec-b">
    {#each others as l (l.id)}{@render lib(l)}{/each}
    {#if !others.length}<div class="row"><span class="t3">None</span></div>{/if}
  </div>
</section>
{/if}
{#if albums && albums.length}
  <section class="sec">
    <div class="sec-h"><Icon name="albums" size={14} /><span class="ttl">Albums</span><a class="act" href="/albums" aria-label="All albums"><Icon name="chevR" size={12} /></a></div>
    <div class="sec-b">
      {#each albums.slice(0, 8) as c (c.id)}
        <a class="row" href="/albums/{c.id}"><span class="chev"></span><Icon name={c.kind === 'smart' ? 'smart' : 'albums'} /><span class="ell">{c.name}</span>{#if c.shared}<span title="Shared" style="color: var(--accent); display: flex"><Icon name="link" size={12} /></span>{/if}{#if !c.mine}<span title="Shared with you by {c.owner.name}"><Avatar name={c.owner.name} size={16} /></span>{/if}<span class="cnt">{compact(c.count)}</span></a>
      {/each}
    </div>
  </section>
{/if}
{#if feature('annotations') || feature('search')}
  <section class="sec">
    <div class="sec-h"><Icon name="grid" size={14} /><span class="ttl">Browse</span></div>
    <div class="sec-b">
      {#if feature('annotations')}
        <a class="row" href="/photos?favourite=true"><span class="chev"></span><Icon name="heart" /><span class="ell">Favourites</span></a>
        <a class="row" href="/keywords"><span class="chev"></span><Icon name="tag" /><span class="ell">Keywords</span></a>
        <a class="row" href="/photos?flag=pick"><span class="chev"></span><Icon name="flag" /><span class="ell">Picked</span></a>
      {/if}
      {#if feature('search')}<a class="row" href="/search?q={encodeURIComponent('noalbum:yes')}"><span class="chev"></span><Icon name="info" /><span class="ell">In no album</span></a>{/if}
      <a class="row" href="/duplicates"><span class="chev"></span><Icon name="dup" /><span class="ell">Duplicates</span></a>
    </div>
  </section>
{/if}

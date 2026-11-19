<script lang="ts">
  // Search results (1.2, proposal 6.6): /search?q=… with the query language, in the same justified grid, grouped by
  // day, with the same operations on a selection. A search that ran out of time says it is partial.
  import Icon from '../components/Icon.svelte';
  import PhotoGrid from '../components/PhotoGrid.svelte';
  import SelectionBar from '../components/SelectionBar.svelte';
  import InfoPanel from '../components/InfoPanel.svelte';
  import { api, type Entry } from '../lib/api';
  import { n } from '../lib/format';
  import { navigate, router, setQuery } from '../lib/router.svelte';
  import { anchor, selection } from '../lib/selection.svelte';
  import { INCLUDE } from '../lib/organise.svelte';
  import { groupDays } from '../lib/timeline.svelte';
  import { openViewer, toggleInfo, ui } from '../lib/ui.svelte';
  import { untrack } from 'svelte';
  import { onAnnotation } from '../lib/changes.svelte';
  import { patchAnnotations } from '../lib/organise.svelte';

  const q = $derived(router.page.query.get('q') || '');
  let text = $state(untrack(() => router.page.query.get('q') || ''));
  let items = $state<Entry[]>([]);
  let next = $state<string | undefined>(undefined);
  let partial = $state(false);
  let loading = $state(false);
  let more = $state(false);
  let error = $state<string | null>(null);
  let seq = 0;

  async function run(reset: boolean) {
    const query = q.trim();
    if (!query) {
      items = [];
      return;
    }
    const my = reset ? ++seq : seq;
    if (reset) {
      loading = true;
      error = null;
      next = undefined;
    } else {
      if (more || !next) return;
      more = true;
    }
    try {
      const r = await api.search({ q: query, cursor: reset ? undefined : next, limit: 500, include: INCLUDE });
      if (my !== seq) return;
      items = reset ? r.items : [...items, ...r.items];
      next = r.next;
      partial = !!r.partial;
    } catch (e) {
      if (my === seq) {
        error = (e as Error).message;
        if (reset) items = [];
      }
    } finally {
      if (my === seq) {
        loading = false;
        more = false;
      }
    }
  }

  $effect(() => {
    void q;
    untrack(() => {
      text = q;
      void run(true);
    });
  });

  $effect(() => {
    ui.scope = { name: q ? 'Search › ' + q : 'Search', count: items.length ? n(items.length) + (next ? '+' : '') + ' photos' : '' };
  });

  const groups = $derived(groupDays(items));
  $effect(() => onAnnotation((a) => patchAnnotations(items, a)));

  function submit(e: Event) {
    e.preventDefault();
    setQuery({ q: text.trim() || null });
  }

  function open(e: Entry, order: Entry[]) {
    navigate(openViewer(order, e, location.pathname + location.search, 'Search'));
  }

  const infoEntry = $derived(anchor.id ? selection.get(anchor.id) || null : null);
  const EXAMPLES = ['rating:>=4', 'flag:pick', 'taken:2026-10', 'kind:raw', 'fav:yes', 'noalbum:yes', 'dup:yes'];
</script>

<div style="display: flex; flex: 1 1 auto; min-height: 0">
  <div style="display: flex; flex-direction: column; flex: 1 1 auto; min-width: 0">
    {#if selection.size}
      <SelectionBar ongone={(ids) => (items = items.filter((e) => !ids.has(e.id)))} onundo={() => run(true)} />
    {:else}
      <form class="bar" onsubmit={submit}>
        <Icon name="search" />
        <input class="inp" style="height: 30px; flex: 1 1 auto; max-width: 640px" type="search" placeholder={'lisbon rating:>=4 taken:2026 -flag:reject'} aria-label="Search" bind:value={text} />
        <button class="btn sm" type="submit">Search</button>
        {#if partial}<span class="pill warn" title="The search ran out of time: these are the photos it found so far">PARTIAL</span>{/if}
        <span class="meta num hide-s">{q ? n(items.length) + (next ? '+' : '') + ' found' : ''}</span>
        <span class="grow"></span>
        <button class="ibtn hide-s" class:on={ui.info} type="button" aria-label="Info panel (I)" onclick={() => toggleInfo()}><Icon name="info" /></button>
      </form>
    {/if}
    {#if !q}
      <div class="empty">
        <div>Search by words in names and paths, and by what is said about the photos.</div>
        <div class="ex">{#each EXAMPLES as x (x)}<a class="chip" href="/search?q={encodeURIComponent(x)}">{x}</a>{/each}</div>
      </div>
    {:else if loading && !items.length}
      <div class="empty"><span class="spinner"></span></div>
    {:else if error && !items.length}
      <div class="empty"><Icon name="alert" size={20} /><div>{error}</div></div>
    {:else if !items.length}
      <div class="empty"><div>No photos match <span class="mono">{q}</span>{partial ? ' in the time a search may take' : ''}.</div></div>
    {:else}
      <PhotoGrid {groups} onopen={open} onnearend={() => next && run(false)} busy={more} />
    {/if}
  </div>
  {#if ui.info}
    <InfoPanel entry={infoEntry} onclose={() => toggleInfo(false)} />
  {/if}
</div>

<style>
  .ex {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    justify-content: center;
    max-width: 520px;
  }
  .ex .chip {
    font-family: var(--mono);
    font-weight: 500;
  }
</style>

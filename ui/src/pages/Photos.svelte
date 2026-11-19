<script lang="ts">
  // The timeline (docs/proposal-ui.md 1.3): everything this person can see, newest first, grouped by day, in
  // justified rows. The scope is in the URL: ?scope=mine|shared|library:<id>|folder:<entryId>.
  import PhotoGrid from '../components/PhotoGrid.svelte';
  import SelectionBar from '../components/SelectionBar.svelte';
  import InfoPanel from '../components/InfoPanel.svelte';
  import Icon from '../components/Icon.svelte';
  import FilterChips from '../components/FilterChips.svelte';
  import { api, type Entry } from '../lib/api';
  import { n, pct } from '../lib/format';
  import { navigate, router, setQuery } from '../lib/router.svelte';
  import { hasMine, hasShared, isMine, libraryById, session, writable } from '../lib/session.svelte';
  import { KINDS, TimelineModel, type Source } from '../lib/timeline.svelte';
  import { onAnnotation, onChange, onFilled } from '../lib/changes.svelte';
  import { patchAnnotations } from '../lib/organise.svelte';
  import { anchor, selection } from '../lib/selection.svelte';
  import { openViewer, toggleInfo, ui } from '../lib/ui.svelte';
  import { status } from '../lib/status.svelte';

  const scope = $derived(router.page.query.get('scope') || 'all');

  let folder = $state<Entry | null>(null);
  $effect(() => {
    const s = scope;
    folder = null;
    if (s.startsWith('folder:')) {
      api.entry(s.slice(7)).then((e) => (folder = e), () => setQuery({ scope: null }));
    }
  });

  function sourcesFor(s: string): { index: Source[]; list: Source[] } {
    const libs = session.libraries;
    if (s.startsWith('library:')) return { index: [{ type: 'library', id: s.slice(8) }], list: [{ type: 'library', id: s.slice(8) }] };
    if (s.startsWith('folder:')) return { index: [{ type: 'folder', id: s.slice(7) }], list: [{ type: 'folder', id: s.slice(7) }] };
    if (s === 'mine' || s === 'shared') {
      const pick = libs.filter((l) => !l.virtual && (s === 'mine' ? isMine(l) : !isMine(l))).map((l) => ({ type: 'library' as const, id: l.id }));
      return { index: [{ type: 'scope', id: s }], list: pick };
    }
    return { index: [{ type: 'all' }], list: [{ type: 'all' }] };
  }

  // Filters (6.3) from the URL: ?rating=>=4&flag=pick&label=red&favourite=true&keyword=Travel/Portugal.
  const filterKey = $derived(['rating', 'flag', 'label', 'favourite', 'keyword'].map((k) => k + '=' + (router.page.query.get(k) || '')).join('&'));
  const filters = $derived(Object.fromEntries(filterKey.split('&').map((x) => x.split('=')).filter(([, v]) => v).map(([k, ...v]) => [k, v.join('=')])));

  let model = $state<TimelineModel | null>(null);
  $effect(() => {
    const src = sourcesFor(scope);
    const m = new TimelineModel(src.index, src.list, filters);
    model = m;
    void m.start();
    return () => m.destroy();
  });

  const groups = $derived(model ? model.groups : []);

  // Live: new photos appear in place, trashed ones leave (1.2).
  function inScope(e: Entry): boolean {
    if (scope.startsWith('library:')) return e.library === scope.slice(8);
    if (scope.startsWith('folder:')) return !!folder && e.library === folder.library && e.path.startsWith(folder.path + '/');
    if (scope === 'mine' || scope === 'shared') {
      const l = libraryById(e.library);
      return !!l && (scope === 'mine') === isMine(l);
    }
    return true;
  }
  $effect(() => {
    const offChange = onChange((c) => {
      if (c.entry.kind === 'folder' || !model) return;
      if (c.type === 'deleted' || inScope(c.entry)) model.apply(c.entry, c.type);
    });
    const offFilled = onFilled((parents) => void reconcile(parents));
    const offAnn = onAnnotation((a) => model && patchAnnotations(model.days.flatMap((d) => d.items || []), a));
    return () => {
      offAnn();
      offChange();
      offFilled();
    };
  });

  // A `filled` event: the photos shown from those folders are read again (renamed, trashed, restored, facts filled in).
  async function reconcile(parents: string[]) {
    const m = model;
    if (!m) return;
    const shown = new Set(m.days.flatMap((d) => d.items || []).map((e) => e.parent));
    for (const p of parents.filter((x) => shown.has(x)).slice(0, 10)) {
      try {
        const now = await api.entriesAll({ parent: p, kind: KINDS });
        const byId = new Map(now.map((e) => [e.id, e]));
        for (const d of m.days) {
          for (const e of d.items || []) {
            if (e.parent !== p) continue;
            const fresh = byId.get(e.id);
            if (!fresh || fresh.trashed) m.apply(e, 'deleted');
            else if (fresh.etag !== e.etag || JSON.stringify(fresh.media) !== JSON.stringify(e.media)) m.apply(fresh, 'updated');
          }
        }
        // Restored or new here: placed in their days.
        const have = new Set(m.days.flatMap((d) => d.items || []).map((e) => e.id));
        for (const e of now) if (!e.trashed && !have.has(e.id)) m.apply(e, 'created');
      } catch {
        /* the next event tries again */
      }
    }
  }

  function open(e: Entry, order: Entry[]) {
    navigate(openViewer(order, e, location.pathname + location.search, crumb || 'Photos'));
  }

  const lib = $derived(scope.startsWith('library:') ? libraryById(scope.slice(8)) : folder ? libraryById(folder.library) : null);
  const crumb = $derived(lib ? lib.name + (folder && folder.path !== '/' ? folder.path.replace(/\//g, ' › ') : '') : '');
  const seg = $derived(scope === 'mine' || scope === 'shared' ? scope : 'all');
  const mineOk = $derived(hasMine());
  const sharedOk = $derived(hasShared());
  const filtered = $derived(Object.keys(filters).length > 0);

  const indexing = $derived(session.libraries.find((l) => l.indexing && (!lib || l.id === lib.id))?.indexing);

  $effect(() => {
    const name = crumb || (seg === 'mine' ? 'Mine' : seg === 'shared' ? 'Shared' : 'Photos');
    const m = model;
    ui.scope = {
      name,
      count: m ? (m.mode === 'list' && !m.exhausted ? n(m.total) + '+ photos' : m.total === 1 ? '1 photo' : n(m.total) + ' photos') : '',
    };
  });

  const infoEntry = $derived(anchor.id ? selection.get(anchor.id) || null : null);
  const showInfo = $derived(ui.info);
  const canUpload = $derived(writable().length > 0);

  function key(e: KeyboardEvent) {
    if (router.route.parts[0] === 'photo') return;
    const t = e.target as HTMLElement;
    if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable) || document.querySelector('.ov')) return;
    if (e.key === 'i' && !e.metaKey && !e.ctrlKey) toggleInfo();
    else if ((e.metaKey || e.ctrlKey) && e.key === 'a' && model) {
      e.preventDefault();
      for (const d of model.days) for (const x of d.items || []) selection.set(x.id, x);
    }
  }
  const bgwork = $derived(status.server?.libraries.find((l) => l.stages?.state === 'scanning'));
</script>

<svelte:window onkeydown={key} />

<div style="display: flex; flex: 1 1 auto; min-height: 0">
  <div style="display: flex; flex-direction: column; flex: 1 1 auto; min-width: 0">
    {#if selection.size}
      <SelectionBar ongone={(ids) => model?.remove(ids)} onundo={(back) => back.forEach((e) => model?.apply({ ...e, trashed: undefined }, 'updated'))} />
    {:else}
      <div class="bar">
        <div class="seg" role="group" aria-label="Whose photos">
          <button class:on={seg === 'all' && !crumb} type="button" onclick={() => setQuery({ scope: null })}>Everything</button>
          <button class:on={seg === 'mine'} type="button" disabled={!mineOk} title={mineOk ? 'Your own libraries' : 'You have no library of your own yet'} onclick={() => setQuery({ scope: 'mine' })}>Mine</button>
          <button class:on={seg === 'shared'} type="button" disabled={!sharedOk} title={sharedOk ? 'Libraries others share with you' : 'Nobody shares a library with you'} onclick={() => setQuery({ scope: 'shared' })}>Shared</button>
        </div>
        {#if crumb}
          <div class="crumbs">
            <span class="crumb"><span class="ell">{crumb}</span><button class="ibtn" type="button" aria-label="Show everything" style="width: 18px; height: 18px" onclick={() => setQuery({ scope: null })}><Icon name="x" size={12} /></button></span>
          </div>
        {/if}
        <span class="meta num hide-s">{model?.mode === 'list' && !model.exhausted ? 'newest ' + n(model.total) + ' so far' : model ? (model.total === 1 ? '1 photo' : n(model.total) + ' photos') : ''}</span>
        <span class="grow"></span>
        <FilterChips />
        <button class="ibtn hide-s" class:on={ui.info} type="button" aria-label="Info panel (I)" title="Info (I)" onclick={() => toggleInfo()}><Icon name="info" /></button>
      </div>
    {/if}

    {#if !model || (model.loading && !model.days.length)}
      <div class="empty"><span class="spinner"></span></div>
    {:else if model.error && !model.days.length}
      <div class="empty"><Icon name="alert" size={20} /><div>{model.error}</div><button class="btn sm" type="button" onclick={() => model?.start()}>Try again</button></div>
    {:else if !model.days.length && model.exhausted}
      <div class="empty">
        {#if filtered}
          <div>No photos match these filters{crumb ? ' in ' + crumb : ''}.</div>
          <button class="btn sm" type="button" onclick={() => setQuery({ rating: null, flag: null, label: null, favourite: null, keyword: null })}>Clear the filters</button>
        {:else if indexing}
          <div class="t2">{lib?.name || 'The library'} is still being read: {n(indexing.done)} of {n(indexing.total)}</div>
          <div class="track"><i style:width="{pct(indexing.done, indexing.total)}%"></i></div>
        {:else if bgwork}
          <div class="t2">{bgwork.name} is still being read. Photos appear here as they are found.</div>
        {:else if !session.libraries.length}
          <div class="t2">No libraries yet. The owner adds them in wirephoto.toml.</div>
        {:else}
          <div>Nothing here yet.</div>
          {#if canUpload}
            <button class="start" type="button" onclick={() => (ui.upload = { files: [], folder: folder?.id || null })}>
              <Icon name="upload" /><div><b>Upload photos</b><span>Or drop them anywhere on this page.</span></div>
            </button>
          {/if}
        {/if}
      </div>
    {:else}
      <PhotoGrid {groups} onneed={(k) => model?.need(k)} onnearend={() => model?.loadMore()} onopen={open} busy={model.more} />
    {/if}
  </div>
  {#if showInfo}
    <InfoPanel entry={infoEntry} onclose={() => toggleInfo(false)} />
  {/if}
</div>

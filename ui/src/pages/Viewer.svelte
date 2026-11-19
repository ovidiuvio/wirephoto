<script lang="ts">
  // The viewer (1.4): one photo, the panels away. The cached 640 at once, then the 1280 or 2560 for the screen (the
  // 2560 only when it is cached already or the photo is not a RAW, as lith does). ← → step through the grid it was
  // opened from; Esc goes back to it.
  import Icon from '../components/Icon.svelte';
  import InfoPanel from '../components/InfoPanel.svelte';
  import { api, previewUrl, type Entry } from '../lib/api';
  import { dayLabel, dayOf, n } from '../lib/format';
  import { back, navigate } from '../lib/router.svelte';
  import { trash } from '../lib/actions';
  import { feature, libraryById } from '../lib/session.svelte';
  import { annotate, INCLUDE, keyChange } from '../lib/organise.svelte';
  import { store, toggleInfo, ui, viewer } from '../lib/ui.svelte';

  let { id }: { id: string } = $props();

  let entry = $state<Entry | null>(null);
  let error = $state<string | null>(null);
  let big = $state<{ id: string; url: string; size: number } | null>(null);
  let strip = $state(store.get('wirephoto.strip') !== 'off');
  let stageW = $state(0);
  let stageH = $state(0);
  const dpr = typeof devicePixelRatio === 'number' ? Math.min(3, devicePixelRatio || 1) : 1;

  const list = $derived(viewer.list);
  const index = $derived(list.findIndex((e) => e.id === id));

  $effect(() => {
    const want = id;
    const known = viewer.list.find((e) => e.id === want);
    error = null;
    if (known) entry = known;
    api.entry(want, feature('annotations') ? INCLUDE : undefined).then(
      (e) => {
        if (want !== id) return;
        // The grid's own entry, freshened: what is changed here shows there too.
        const k = viewer.list.find((x) => x.id === want);
        if (k) {
          Object.assign(k, e);
          entry = k;
        } else entry = e;
        // Opened from a link: step through its folder.
        if (!viewer.list.some((x) => x.id === e.id) && e.parent) {
          viewer.back = '/folders/' + e.parent;
          viewer.label = 'Folder';
          api.entriesAll({ parent: e.parent, kind: 'image,raw,video', sort: 'name' }).then((all) => {
            if (!viewer.list.some((x) => x.id === e.id)) viewer.list = all.filter((x) => !x.trashed);
          });
        }
      },
      (err) => {
        if (!known) error = (err as Error).message;
      },
    );
  });

  // The larger preview for the screen, swapped in when it has loaded.
  $effect(() => {
    const e = entry;
    if (!e || !e.urls?.preview || e.kind === 'video' || !stageW) return;
    const need = Math.max(stageW, stageH) * dpr;
    const want = need > 1280 ? 2560 : 1280;
    let cancelled = false;
    const tryLoad = (size: number, cachedOnly: boolean, orElse?: () => void) => {
      const url = previewUrl(e, size)! + (cachedOnly ? '&cached=only' : '');
      const img = new Image();
      img.decoding = 'async';
      img.onload = () => {
        if (!cancelled) big = { id: e.id, url, size };
      };
      img.onerror = () => {
        if (!cancelled) orElse?.();
      };
      img.src = url;
    };
    if (want === 2560 && e.kind === 'raw') tryLoad(2560, true, () => tryLoad(1280, false));
    else tryLoad(want, false);
    return () => {
      cancelled = true;
    };
  });

  const small = $derived(entry ? previewUrl(entry, 640) : null);
  const shownUrl = $derived(big && entry && big.id === entry.id ? big.url : small);
  // What is on screen: the size asked for, or the original's when it is smaller (a preview is never larger).
  const res = $derived(Math.min(big && entry && big.id === entry.id ? big.size : 640, Math.max(entry?.media?.width || Infinity, entry?.media?.height || 0)));
  const ar = $derived(entry?.media?.width && entry.media.height ? entry.media.width / entry.media.height : 1.5);

  function go(d: number) {
    const i = index + d;
    if (i >= 0 && i < list.length) navigate('/photo/' + encodeURIComponent(list[i].id), { replace: true });
  }

  function close() {
    back(viewer.back || '/photos');
  }

  async function toTrash() {
    if (!entry) return;
    const e = entry;
    const next = list[index + 1] || list[index - 1];
    await trash([e], (gone) => {
      if (!gone.has(e.id)) return;
      viewer.list = viewer.list.filter((x) => x.id !== e.id);
      if (next) navigate('/photo/' + encodeURIComponent(next.id), { replace: true });
      else close();
    });
  }

  function key(e: KeyboardEvent) {
    if (document.querySelector('.ov')) return;
    const t = e.target as HTMLElement;
    if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA')) return;
    if (entry && feature('annotations') && !e.metaKey && !e.ctrlKey) {
      if (e.key.toLowerCase() === 'k') {
        e.preventDefault();
        ui.dialog = { kind: 'keywords', entries: [entry] };
        return;
      }
      if (e.key.toLowerCase() === 'a' && feature('collections')) {
        e.preventDefault();
        ui.dialog = { kind: e.shiftKey ? 'new-album' : 'albums', entries: [entry] };
        return;
      }
      const set = keyChange(e, [entry]);
      if (set) {
        e.preventDefault();
        void annotate([entry], set, { quiet: true });
        // Shift with a culling key applies it and moves on (Lightroom).
        if (e.shiftKey) go(1);
        return;
      }
    }
    if (e.key === 'ArrowRight') go(1);
    else if (e.key === 'ArrowLeft') go(-1);
    else if (e.key === 'Escape') close();
    else if (e.key === 'i' || e.key === 'I') toggleInfo();
    else if (e.key === 'f' || e.key === 'F') {
      strip = !strip;
      store.set('wirephoto.strip', strip ? 'on' : 'off');
    } else if (e.key === 'Delete' || e.key === 'Backspace') void toTrash();
    else return;
    e.preventDefault();
  }

  // Swipe on phones.
  let touch: { x: number; y: number } | null = null;
  function tstart(e: TouchEvent) {
    touch = { x: e.touches[0].clientX, y: e.touches[0].clientY };
  }
  function tend(e: TouchEvent) {
    if (!touch) return;
    const dx = e.changedTouches[0].clientX - touch.x;
    const dy = e.changedTouches[0].clientY - touch.y;
    touch = null;
    if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy)) go(dx < 0 ? 1 : -1);
    else if (dy > 90) close();
  }

  // The filmstrip: a window of the list around the photo.
  const film = $derived.by(() => {
    if (index < 0) return [];
    const from = Math.max(0, index - 12);
    return list.slice(from, from + 25);
  });

  let stripEl: HTMLDivElement | undefined = $state();
  $effect(() => {
    void id;
    void film;
    queueMicrotask(() => stripEl?.querySelector('.th.on')?.scrollIntoView({ block: 'nearest', inline: 'center' }));
  });

  const when = $derived(entry?.media?.taken ? dayLabel(dayOf(entry.media.taken)) : '');
</script>

<svelte:window onkeydown={key} />

<div class="shell viewer">
  <header class="tb">
    <div class="tb-brand"><div class="mark"><Icon name="mark" size={20} /></div></div>
    <button class="chip" type="button" style="margin-right: 14px" onclick={close}><Icon name="chevL" size={14} />{viewer.label || 'Photos'}</button>
    <span class="ell" style="font-size: 13px; font-weight: 600; min-width: 0">{entry?.name || ''}</span>
    {#if index >= 0}<span class="t3 num hide-s" style="font-size: 11px; margin-left: 10px; white-space: nowrap">{n(index + 1)} of {n(list.length)}{when ? ' · ' + when : ''}</span>{/if}
    <div class="tb-right">
      {#if entry?.urls?.content}<a class="tile" href={entry.urls.content} download={entry.name} data-external aria-label="Download" data-tip="Download"><Icon name="download" size={20} /></a>{/if}
      <button class="tile hide-s" class:on={ui.info} type="button" aria-label="Info (I)" data-tip="Info (I)" onclick={() => toggleInfo()}><Icon name="info" size={20} duo /></button>
      {#if entry && libraryById(entry.library) && !libraryById(entry.library)?.readOnly && libraryById(entry.library)?.access !== 'read'}
        <button class="tile" type="button" aria-label="Move to trash (Delete)" data-tip="Move to trash" onclick={toTrash}><Icon name="trash" size={20} /></button>
      {/if}
    </div>
  </header>
  <div class="app">
    <main class="main">
      <div class="stage-v" role="region" aria-label="Photo" bind:clientWidth={stageW} bind:clientHeight={stageH} ontouchstart={tstart} ontouchend={tend}>
        {#if error}
          <div class="empty"><Icon name="alert" size={20} /><div>{error}</div><button class="btn sm" type="button" onclick={close}>Back</button></div>
        {:else if entry}
          {#key entry.id}
            {#if entry.kind === 'video' && entry.urls?.content}
              <!-- svelte-ignore a11y_media_has_caption -->
              <video class="photo" controls autoplay playsinline src={entry.urls.content} poster={previewUrl(entry, 1280) || undefined} style:aspect-ratio={ar}></video>
            {:else if shownUrl}
              <img class="photo" src={shownUrl} alt={entry.name} style:aspect-ratio={ar} style:background-color={entry.media?.color} />
            {:else}
              <div class="empty"><Icon name="file" size={20} /><div>No preview for {entry.name}.</div></div>
            {/if}
          {/key}
          {#if index > 0}<button class="step" type="button" aria-label="Previous (←)" style="left: 16px" onclick={() => go(-1)}><Icon name="chevL" size={22} /></button>{/if}
          {#if index >= 0 && index < list.length - 1}<button class="step" type="button" aria-label="Next (→)" style="right: 16px" onclick={() => go(1)}><Icon name="chevR" size={22} /></button>{/if}
          {#if entry.kind !== 'video' && shownUrl}<span class="pill respill">{res} PX</span>{/if}
        {/if}
      </div>
      {#if strip && film.length > 1}
        <div class="strip" aria-label="Filmstrip" bind:this={stripEl}>
          {#each film as t (t.id)}
            {@const r = t.media?.width && t.media.height ? t.media.width / t.media.height : 1.5}
            <button class="th" class:on={t.id === id} type="button" aria-label={t.name} style:width="{Math.round(60 * Math.max(0.5, Math.min(2, r)))}px" style:background-color={t.media?.color} onclick={() => navigate('/photo/' + encodeURIComponent(t.id), { replace: true })}>
              {#if t.urls?.preview}<img src={previewUrl(t, 160)} alt="" loading="lazy" />{/if}
            </button>
          {/each}
        </div>
      {/if}
    </main>
    {#if ui.info}
      <InfoPanel {entry} preview={false} />
    {/if}
  </div>
</div>

<style>
  .viewer :global(.info) {
    border-left: 1px solid var(--border);
  }
  .stage-v {
    flex: 1 1 auto;
    min-height: 0;
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 28px 84px;
    background: var(--bg-primary);
    overflow: hidden;
  }
  .photo {
    max-height: 100%;
    max-width: 100%;
    object-fit: contain;
    border-radius: 2px;
    box-shadow: 0 8px 32px rgba(0, 0, 0, 0.5), 0 2px 8px rgba(0, 0, 0, 0.3);
    animation: fade 0.2s var(--ease);
    background: var(--bg-tertiary);
  }
  img.photo {
    height: auto;
    width: auto;
  }
  .step {
    position: absolute;
    top: 50%;
    transform: translateY(-50%);
    width: 44px;
    height: 44px;
    border-radius: 22px;
    border: 0;
    background: rgba(20, 20, 22, 0.55);
    color: #f5f5f7;
    opacity: 0.7;
    display: flex;
    align-items: center;
    justify-content: center;
    transition: background var(--fast), opacity var(--fast);
  }
  .step:hover {
    background: rgba(40, 40, 44, 0.85);
    opacity: 1;
  }
  .respill {
    position: absolute;
    left: 20px;
    top: 16px;
    background: rgba(0, 0, 0, 0.5);
  }
  .strip {
    height: 84px;
    flex: none;
    display: flex;
    gap: 6px;
    align-items: center;
    padding: 0 12px;
    background: var(--bg-chrome);
    border-top: 1px solid var(--border);
    overflow-x: auto;
    scrollbar-width: none;
  }
  .th {
    height: 60px;
    flex: none;
    border-radius: 4px;
    border: 1px solid rgba(255, 255, 255, 0.06);
    padding: 0;
    opacity: 0.72;
    position: relative;
    overflow: hidden;
    background: var(--bg-secondary);
  }
  .th img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .th:hover {
    opacity: 1;
  }
  .th.on {
    opacity: 1;
    border-color: rgba(255, 255, 255, 0.28);
  }
  .th.on::after {
    content: '';
    position: absolute;
    left: 7px;
    bottom: 4px;
    width: 18px;
    height: 2px;
    border-radius: 1px;
    background: var(--accent);
  }
  @media (max-width: 767px) {
    .stage-v {
      padding: 0;
    }
    .step,
    .strip {
      display: none;
    }
  }
</style>

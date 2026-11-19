<script lang="ts">
  // The guest page (1.7): /s/<token>, no account. The album's banner and title, its photos in justified rows, a
  // viewer with swipe, Download all when the link allows it, and a password form when it has one. Phone first, and
  // its own small chunk: guests never load the app.
  import { untrack } from 'svelte';
  import { justify, previewSize } from '../lib/layout';

  let { token }: { token: string } = $props();

  interface Info {
    title?: string;
    count?: number;
    cover?: (Item & { focus?: string | null }) | null;
    allow?: string[];
    maxPreview?: number | null;
    expires?: string | null;
    password?: boolean;
    locked?: boolean;
  }
  interface Item {
    id: string;
    kind: string;
    width?: number;
    height?: number;
    color?: string | null;
    duration?: number | null;
    preview?: string | null;
    taken?: string | null;
    caption?: string | null;
    name?: string;
    size?: number;
    content?: string;
  }

  const base = '/v1/s/' + encodeURIComponent(untrack(() => token));
  let info = $state<Info | null>(null);
  let gone = $state('');
  let items = $state<Item[]>([]);
  let next = $state<string | null>(null);
  let loading = $state(false);
  let password = $state('');
  let pwError = $state('');
  let busy = $state(false);

  async function problem(r: Response): Promise<string> {
    try {
      const b = await r.json();
      return b.detail || b.title || '';
    } catch {
      return '';
    }
  }

  async function load() {
    const r = await fetch(base, { credentials: 'same-origin', cache: 'no-store' });
    if (!r.ok) {
      gone = r.status === 404 ? 'This link does not work: it has expired, or it was turned off.' : (await problem(r)) || 'This page could not be opened.';
      return;
    }
    info = await r.json();
    if (info && !info.locked) {
      document.title = (info.title || 'Photos') + ' · wirephoto';
      void more();
    }
  }
  void load();

  async function more() {
    if (loading) return;
    loading = true;
    try {
      const r = await fetch(base + '/items?limit=200' + (next ? '&cursor=' + encodeURIComponent(next) : ''), { credentials: 'same-origin', cache: 'no-store' });
      if (r.status === 401) {
        info = { password: true, locked: true };
        return;
      }
      if (!r.ok) throw new Error((await problem(r)) || 'The photos could not be read.');
      const b = await r.json();
      items = [...items, ...b.items];
      next = b.next || null;
    } catch (e) {
      gone = (e as Error).message;
    } finally {
      loading = false;
    }
  }

  async function unlock(e: Event) {
    e.preventDefault();
    busy = true;
    pwError = '';
    try {
      const r = await fetch(base + '/unlock', { method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/json', 'X-Wirephoto': '1' }, body: JSON.stringify({ password }) });
      if (r.status === 401) pwError = 'That password is not right.';
      else if (!r.ok) pwError = (await problem(r)) || 'It could not be unlocked.';
      else {
        password = '';
        await load();
      }
    } finally {
      busy = false;
    }
  }

  // ---- the grid ----
  let width = $state(0);
  const phone = typeof matchMedia !== 'undefined' && matchMedia('(max-width: 767px)').matches;
  const rowH = phone ? 120 : 200;
  const pad = phone ? 8 : 24;
  const dpr = typeof devicePixelRatio === 'number' ? Math.min(3, devicePixelRatio || 1) : 1;
  const max = $derived(info?.maxPreview || 2560);
  const sizes = $derived([160, 320, 480, 640, 1280, 2560].filter((s) => s <= max));
  const layout = $derived(width ? justify([{ key: 'all', items: items.map((it) => ({ id: it.id, ratio: it.width && it.height ? it.width / it.height : null })) }], width, rowH, 4, 0, pad) : null);
  const url = (it: Item, w: number, h: number) => it.preview?.replace('{size}', String(previewSize(w, h, dpr, sizes.length ? sizes : [640]))) || '';

  function scrolled(e: Event) {
    const el = e.currentTarget as HTMLElement;
    if (next && el.scrollTop + el.clientHeight * 2 > el.scrollHeight) void more();
  }

  // ---- the viewer ----
  let at = $state<number | null>(null);
  const cur = $derived(at === null ? null : items[at]);
  const big = $derived(cur ? url(cur, Math.min(2560, (typeof innerWidth === 'number' ? innerWidth : 1280) * dpr), Math.min(2560, (typeof innerHeight === 'number' ? innerHeight : 800) * dpr)) : '');
  function go(d: number) {
    if (at === null) return;
    const i = at + d;
    if (i >= 0 && i < items.length) at = i;
    if (next && i > items.length - 5) void more();
  }
  function key(e: KeyboardEvent) {
    if (at === null) return;
    if (e.key === 'ArrowRight') go(1);
    else if (e.key === 'ArrowLeft') go(-1);
    else if (e.key === 'Escape') at = null;
    else return;
    e.preventDefault();
  }
  let touch: { x: number; y: number } | null = null;
  function tend(e: TouchEvent) {
    if (!touch) return;
    const dx = e.changedTouches[0].clientX - touch.x;
    const dy = e.changedTouches[0].clientY - touch.y;
    touch = null;
    if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy)) go(dx < 0 ? 1 : -1);
    else if (dy > 90) at = null;
  }

  // The album's chosen focal point ("x,y" in 0–1), else the middle.
  function focusPosition(f: string | null | undefined): string {
    const [x, y] = (f || '').split(',').map(Number);
    return Number.isFinite(x) && Number.isFinite(y) ? `${x * 100}% ${y * 100}%` : '50% 50%';
  }
  const coverUrl = $derived(info?.cover?.preview?.replace('{size}', String(Math.min(max, 1280))) || '');
  const when = (iso?: string | null) => (iso ? new Date(iso).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }) : '');
  const allows = (a: string) => !!info?.allow?.includes(a);
</script>

<svelte:window onkeydown={key} />

<div class="g" onscroll={scrolled}>
  {#if gone}
    <div class="center"><div class="card"><h1>Nothing to show</h1><p>{gone}</p></div></div>
  {:else if !info}
    <div class="center"><span class="spin"></span></div>
  {:else if info.locked}
    <div class="center">
      <form class="card" onsubmit={unlock}>
        <h1>This album has a password</h1>
        <p>Whoever sent you the link has it.</p>
        <input type="password" aria-label="Password" autocomplete="current-password" bind:value={password} required />
        {#if pwError}<p class="err" role="alert">{pwError}</p>{/if}
        <button class="pri" type="submit" disabled={busy || !password}>Open</button>
      </form>
    </div>
  {:else}
    <header class="banner" style:background-color={info.cover?.color || '#1c1c1e'}>
      {#if coverUrl}<img src={coverUrl} alt="" style:object-position={focusPosition(info.cover?.focus)} />{/if}
      <div class="bin">
        <h1>{info.title || 'Photos'}</h1>
        <p>{info.count === 1 ? '1 photo' : (info.count || 0).toLocaleString() + ' photos'}{info.expires ? ' · until ' + when(info.expires) : ''}</p>
      </div>
      {#if allows('zip')}<a class="dl" href={base + '/zip'} download>Download all</a>{/if}
    </header>
    <main bind:clientWidth={width} class="grid" style:height={layout ? layout.height + 'px' : undefined}>
      {#if layout}
        {#each items as it, k (it.id)}
          {@const b = layout.boxes.get(it.id)}
          {#if b}
            <button class="cell" type="button" aria-label={it.name || it.caption || 'Photo ' + (k + 1)} style:left="{b.x}px" style:top="{b.y}px" style:width="{b.w}px" style:height="{b.h}px" style:background-color={it.color || '#2c2c2e'} onclick={() => (at = k)}>
              {#if it.preview}<img src={url(it, b.w, b.h)} alt="" loading="lazy" decoding="async" />{/if}
              {#if it.kind === 'video'}<span class="vid">▶</span>{/if}
            </button>
          {/if}
        {/each}
      {/if}
    </main>
    {#if loading}<div class="center small"><span class="spin"></span></div>{/if}
    <footer>via wirephoto</footer>
  {/if}
</div>

{#if cur}
  <div class="viewer" role="dialog" aria-label="Photo" tabindex="-1" ontouchstart={(e) => (touch = { x: e.touches[0].clientX, y: e.touches[0].clientY })} ontouchend={tend}>
    {#if cur.kind === 'video' && cur.content}
      <!-- svelte-ignore a11y_media_has_caption -->
      <video src={cur.content} poster={big} controls autoplay playsinline></video>
    {:else}
      {#key cur.id}<img src={big} alt={cur.caption || cur.name || ''} style:background-color={cur.color || undefined} />{/key}
    {/if}
    <div class="vbar">
      <button type="button" aria-label="Close" onclick={() => (at = null)}>✕</button>
      <span class="grow">{cur.caption || ''}{cur.taken ? (cur.caption ? ' · ' : '') + when(cur.taken) : ''}</span>
      <span class="pos">{(at || 0) + 1} / {info?.count || items.length}</span>
      {#if cur.content}<a href={cur.content} download={cur.name || ''}>Download</a>{/if}
    </div>
    {#if at! > 0}<button class="step l" type="button" aria-label="Previous" onclick={() => go(-1)}>‹</button>{/if}
    {#if at! < items.length - 1}<button class="step r" type="button" aria-label="Next" onclick={() => go(1)}>›</button>{/if}
  </div>
{/if}

<style>
  :global(html),
  :global(body) {
    margin: 0;
    height: 100%;
    background: var(--bg-primary);
    color: var(--text-1);
    font-family: var(--font);
    font-size: 14px;
    -webkit-font-smoothing: antialiased;
  }
  :global(#app) {
    height: 100%;
  }
  :global(*) {
    box-sizing: border-box;
  }
  .g {
    height: 100%;
    overflow-y: auto;
  }
  .center {
    min-height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px 16px;
  }
  .center.small {
    min-height: 0;
  }
  .card {
    width: 360px;
    max-width: 100%;
    background: var(--bg-secondary);
    border-radius: 16px;
    padding: 24px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    box-shadow: var(--shadow-modal);
  }
  h1 {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
  }
  p {
    margin: 0;
    color: var(--text-2);
    font-size: 13px;
    line-height: 1.45;
  }
  .err {
    color: var(--danger-text);
  }
  input {
    height: 40px;
    border-radius: 8px;
    border: 1px solid rgba(255, 255, 255, 0.12);
    background: rgba(0, 0, 0, 0.25);
    color: var(--text-1);
    font: inherit;
    padding: 0 12px;
  }
  input:focus {
    outline: none;
    border-color: rgba(var(--accent-rgb), 0.6);
  }
  .pri {
    height: 40px;
    border: 0;
    border-radius: 8px;
    background: var(--accent);
    color: var(--on-accent);
    font: inherit;
    font-weight: 600;
  }
  .banner {
    position: relative;
    height: 260px;
    overflow: hidden;
  }
  .banner img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .banner::after {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(transparent 25%, rgba(17, 17, 19, 0.95));
  }
  .bin {
    position: absolute;
    left: 24px;
    right: 160px;
    bottom: 20px;
    z-index: 1;
  }
  .bin h1 {
    font-size: 28px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .bin p {
    color: rgba(245, 245, 247, 0.75);
    margin-top: 4px;
  }
  .dl {
    position: absolute;
    right: 24px;
    bottom: 22px;
    z-index: 1;
    height: 36px;
    padding: 0 16px;
    border-radius: 8px;
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
    font-size: 13px;
    display: flex;
    align-items: center;
    text-decoration: none;
  }
  .grid {
    position: relative;
    margin-top: 16px;
  }
  .cell {
    position: absolute;
    border: 0;
    padding: 0;
    border-radius: 4px;
    overflow: hidden;
    cursor: zoom-in;
  }
  .cell img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .vid {
    position: absolute;
    right: 6px;
    bottom: 6px;
    font-size: 11px;
    background: rgba(0, 0, 0, 0.55);
    color: #fff;
    border-radius: 4px;
    padding: 2px 6px;
  }
  footer {
    text-align: center;
    padding: 32px 16px 40px;
    font-size: 11px;
    color: var(--text-3);
  }
  .viewer {
    position: fixed;
    inset: 0;
    background: #0b0b0c;
    z-index: 10;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .viewer img,
  .viewer video {
    max-width: 100%;
    max-height: calc(100% - 56px);
    object-fit: contain;
  }
  .vbar {
    position: absolute;
    left: 0;
    right: 0;
    top: 0;
    height: 48px;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 12px;
    background: linear-gradient(rgba(0, 0, 0, 0.6), transparent);
    font-size: 13px;
  }
  .vbar button {
    border: 0;
    background: none;
    color: #fff;
    font-size: 18px;
    width: 36px;
    height: 36px;
  }
  .vbar a {
    color: var(--accent-hover);
    font-weight: 600;
    text-decoration: none;
  }
  .grow {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pos {
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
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
    color: #fff;
    font-size: 26px;
    line-height: 1;
  }
  .step.l {
    left: 16px;
  }
  .step.r {
    right: 16px;
  }
  .spin {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    border: 2px solid rgba(255, 255, 255, 0.12);
    border-top-color: var(--accent);
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (max-width: 767px) {
    .banner {
      height: 200px;
    }
    .bin {
      left: 16px;
      right: 16px;
      bottom: 64px;
    }
    .dl {
      left: 16px;
      right: auto;
      bottom: 16px;
    }
    .step {
      display: none;
    }
  }
</style>

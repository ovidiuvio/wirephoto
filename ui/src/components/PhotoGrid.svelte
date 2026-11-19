<script lang="ts" module>
  import type { Entry } from '../lib/api';

  /** A group of the grid: a day of the timeline (its photos known, or only how many), or a folder's photos. */
  export interface GridGroup {
    key: string;
    label: string;
    meta?: string;
    count: number;
    aspect: number;
    items: Entry[] | null;
  }
</script>

<script lang="ts">
  // The photo grid (docs/proposal-ui.md 2.7, 3.2): lith's justified rows, virtualised by group. A group whose photos
  // are not loaded takes its estimated height (count × mean shape), so the scroll is the right length from the start;
  // its real rows replace the estimate when it loads, with the scroll anchored so nothing jumps.
  import { untrack, type Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import Scrubber from './Scrubber.svelte';
  import { previewUrl } from '../lib/api';
  import { estimateHeight, firstVisible, GAP, HEADER, justify, PAD, previewSize, type Box } from '../lib/layout';
  import { badge } from '../lib/format';
  import { clear as clearSelection, extend, selection, selectAll, toggle } from '../lib/selection.svelte';
  import { setRowHeight, ui } from '../lib/ui.svelte';
  import { annotate, labelColor, labelName } from '../lib/organise.svelte';
  import { feature } from '../lib/session.svelte';
  import { ic } from '../lib/icons';

  let {
    groups,
    onneed,
    onnearend,
    onopen,
    top,
    scrubber = true,
    headers = true,
    busy = false,
    onreorder,
  }: {
    groups: GridGroup[];
    onneed?: (key: string) => void;
    onnearend?: () => void;
    onopen: (e: Entry, order: Entry[]) => void;
    top?: Snippet;
    scrubber?: boolean;
    headers?: boolean;
    busy?: boolean;
    /** Custom order (an album): dragging photos onto another moves them before it, or after it on its right half. */
    onreorder?: (ids: string[], before: string | null) => void;
  } = $props();

  let scroller: HTMLDivElement | undefined = $state();
  let topEl: HTMLDivElement | undefined = $state();
  let width = $state(0);
  let vh = $state(0);
  let scrollTop = $state(0);
  let topH = $state(0);
  const dpr = typeof devicePixelRatio === 'number' ? Math.min(3, devicePixelRatio || 1) : 1;
  const header = $derived(headers ? HEADER : 12);
  // Grid cells stop at the 640, which the server makes ahead of time (2.7: 320 for small rows at 2×, 640 above).
  const GRID_SIZES = [160, 320, 480, 640];

  interface Block {
    g: GridGroup;
    top: number;
    height: number;
    boxes: Map<string, Box> | null;
  }

  // Exact rows per loaded group, kept while the width, row height and items stay the same.
  const cache = new Map<string, { w: number; rh: number; items: Entry[]; boxes: Map<string, Box>; height: number }>();

  const blocks = $derived.by<Block[]>(() => {
    const w = width;
    const rh = ui.rowHeight;
    const out: Block[] = [];
    if (!w) return out;
    let y = topH;
    for (const g of groups) {
      let height: number;
      let boxes: Map<string, Box> | null = null;
      if (g.items) {
        let c = cache.get(g.key);
        if (!c || c.w !== w || c.rh !== rh || c.items !== g.items) {
          const sized = g.items.map((e) => ({ id: e.id, ratio: ratio(e) }));
          const j = justify([{ key: g.key, items: sized }], w, rh, GAP, header, PAD);
          c = { w, rh, items: g.items, boxes: j.boxes, height: j.height };
          cache.set(g.key, c);
        }
        boxes = c.boxes;
        height = c.height;
      } else {
        height = estimateHeight(g.count, g.aspect, w, rh, GAP, header, PAD);
      }
      out.push({ g, top: y, height, boxes });
      y += height;
    }
    return out;
  });

  const total = $derived(blocks.length ? blocks[blocks.length - 1].top + blocks[blocks.length - 1].height + 16 : topH);
  const tops = $derived(blocks.map((b) => b.top));
  const heights = $derived(blocks.map((b) => b.height));

  /** Every loaded photo in reading order: the viewer's ← → and Shift ranges. */
  const order = $derived(groups.flatMap((g) => g.items || []));

  // What is drawn: the groups from one screen above to two below.
  const range = $derived.by(() => {
    const from = scrollTop - vh;
    const to = scrollTop + vh * 2;
    const a = firstVisible(tops, heights, from);
    let b = a;
    while (b < blocks.length && blocks[b].top < to) b++;
    return { a, b, from, to };
  });

  const shown = $derived(blocks.slice(range.a, range.b));

  // Ask for the photos of groups on screen (and one screen either side) that are not loaded.
  $effect(() => {
    const want = shown.filter((b) => !b.g.items).map((b) => b.g.key);
    untrack(() => want.forEach((k) => onneed?.(k)));
  });

  $effect(() => {
    if (onnearend && total > 0 && scrollTop + vh * 3 >= total) untrack(() => onnearend());
  });

  // Anchoring: the group at the top of the screen keeps its place when groups above it change height.
  let anchor: { key: string; frac: number } | null = null;
  function remember() {
    const i = firstVisible(tops, heights, scrollTop);
    const b = blocks[i];
    anchor = b && scrollTop > topH ? { key: b.g.key, frac: (scrollTop - b.top) / Math.max(1, b.height) } : null;
  }
  $effect(() => {
    const bs = blocks;
    if (!anchor || !scroller) return;
    const b = bs.find((x) => x.g.key === anchor!.key);
    if (!b) return;
    const want = Math.round(b.top + anchor.frac * b.height);
    if (Math.abs(want - scroller.scrollTop) > 1) {
      scroller.scrollTop = want;
      scrollTop = scroller.scrollTop;
    }
  });

  let raf = 0;
  function onscroll() {
    if (raf) return;
    raf = requestAnimationFrame(() => {
      raf = 0;
      if (!scroller) return;
      scrollTop = scroller.scrollTop;
      remember();
    });
  }

  $effect(() => {
    if (!topEl) {
      topH = 0;
      return;
    }
    const ro = new ResizeObserver(() => (topH = topEl ? topEl.offsetHeight : 0));
    ro.observe(topEl);
    return () => ro.disconnect();
  });

  function ratio(e: Entry): number | null {
    const m = e.media;
    return m && m.width && m.height ? m.width / m.height : null;
  }

  const selecting = $derived(selection.size > 0);
  const canAnnotate = $derived(feature('annotations'));

  function cellClick(ev: MouseEvent, e: Entry) {
    if (ev.shiftKey) {
      ev.preventDefault();
      extend(e, order);
    } else if (ev.metaKey || ev.ctrlKey || selecting) {
      ev.preventDefault();
      toggle(e);
    } else onopen(e, order);
  }

  function chkClick(ev: MouseEvent, e: Entry) {
    ev.stopPropagation();
    if (ev.shiftKey) extend(e, order);
    else toggle(e);
  }

  function cellKey(ev: KeyboardEvent, e: Entry) {
    if (ev.key === ' ') {
      ev.preventDefault();
      if (ev.shiftKey) extend(e, order);
      else toggle(e);
    } else if (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft') {
      ev.preventDefault();
      const i = order.findIndex((x) => x.id === e.id) + (ev.key === 'ArrowRight' ? 1 : -1);
      if (i >= 0 && i < order.length) focusCell(order[i].id);
    }
  }

  function focusCell(id: string) {
    const el = scroller?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"] .open`);
    if (el) {
      el.focus();
      el.scrollIntoView({ block: 'nearest' });
    }
  }

  function dayAll(g: GridGroup) {
    return !!g.items?.length && g.items.every((e) => selection.has(e.id));
  }

  // Ctrl + wheel and pinch change the row height (2.7), anchored where the pointer is.
  function wheel(e: WheelEvent) {
    if (!e.ctrlKey) return;
    e.preventDefault();
    remember();
    setRowHeight(ui.rowHeight * Math.exp(-e.deltaY / 300));
  }

  /** Scrolls so the group starts at the top (the scrubber). */
  export function scrollToGroup(key: string, within = 0) {
    const b = blocks.find((x) => x.g.key === key);
    if (!b || !scroller) return;
    anchor = null;
    scroller.scrollTop = b.top + within * b.height;
    scrollTop = scroller.scrollTop;
    remember();
  }

  // ---- drag to reorder ----
  let dragIds: string[] = [];
  let dropAt = $state<{ id: string; after: boolean } | null>(null);
  function dragstart(ev: DragEvent, e: Entry) {
    if (!onreorder) return;
    dragIds = selection.has(e.id) ? order.filter((x) => selection.has(x.id)).map((x) => x.id) : [e.id];
    ev.dataTransfer?.setData('application/x-wirephoto-ids', dragIds.join(','));
    if (ev.dataTransfer) ev.dataTransfer.effectAllowed = 'move';
  }
  function dragover(ev: DragEvent, e: Entry) {
    if (!onreorder || !dragIds.length || dragIds.includes(e.id)) return;
    ev.preventDefault();
    const r = (ev.currentTarget as HTMLElement).getBoundingClientRect();
    dropAt = { id: e.id, after: ev.clientX > r.left + r.width / 2 };
  }
  function drop(ev: DragEvent) {
    if (!onreorder || !dropAt || !dragIds.length) return;
    ev.preventDefault();
    ev.stopPropagation();
    const i = order.findIndex((x) => x.id === dropAt!.id);
    let before: string | null = dropAt.after ? (order.slice(i + 1).find((x) => !dragIds.includes(x.id))?.id ?? null) : dropAt.id;
    const ids = dragIds;
    dropAt = null;
    dragIds = [];
    onreorder(ids, before);
  }
  function dragend() {
    dropAt = null;
    dragIds = [];
  }

  // ---- the lasso (1.3): drag over the grid's ground to select what it touches; Shift or Ctrl/⌘ adds ----
  let canvas: HTMLDivElement | undefined = $state();
  let lasso = $state<{ x0: number; y0: number; x1: number; y1: number } | null>(null);
  let lassoBase: Map<string, Entry> | null = null;
  let lassoMoved = false;
  let autoScroll = 0;
  function at(e: PointerEvent) {
    const r = canvas!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  }
  function lassoDown(e: PointerEvent) {
    if (e.button !== 0 || e.pointerType !== 'mouse' || !canvas) return;
    const t = e.target as HTMLElement;
    // Only on the grid's own ground (between cells, beside rows, on day headers), never on what sits above the grid.
    if (t.closest('.cell, button, a, input') || (t !== canvas && !t.closest('.dayh, .dayph'))) return;
    const p = at(e);
    lassoBase = e.shiftKey || e.ctrlKey || e.metaKey ? new Map(selection) : new Map();
    lassoMoved = false;
    lasso = { x0: p.x, y0: p.y, x1: p.x, y1: p.y };
    scroller?.setPointerCapture(e.pointerId);
    e.preventDefault();
  }
  function lassoMove(e: PointerEvent) {
    if (!lasso || !canvas || !scroller) return;
    const p = at(e);
    lasso.x1 = p.x;
    lasso.y1 = p.y;
    if (!lassoMoved && Math.abs(lasso.x1 - lasso.x0) + Math.abs(lasso.y1 - lasso.y0) < 6) return;
    lassoMoved = true;
    // Near the top or bottom edge, the grid scrolls on.
    const r = scroller.getBoundingClientRect();
    clearInterval(autoScroll);
    const edge = e.clientY < r.top + 40 ? -1 : e.clientY > r.bottom - 40 ? 1 : 0;
    if (edge) autoScroll = window.setInterval(() => scroller && (scroller.scrollTop += edge * 18), 30);
    const x0 = Math.min(lasso.x0, lasso.x1);
    const x1 = Math.max(lasso.x0, lasso.x1);
    const y0 = Math.min(lasso.y0, lasso.y1);
    const y1 = Math.max(lasso.y0, lasso.y1);
    const hit = new Map(lassoBase);
    for (const b of blocks) {
      if (!b.boxes || !b.g.items || b.top > y1 || b.top + b.height < y0) continue;
      for (const it of b.g.items) {
        const bx = b.boxes.get(it.id);
        if (bx && bx.x < x1 && bx.x + bx.w > x0 && b.top + bx.y < y1 && b.top + bx.y + bx.h > y0) hit.set(it.id, it);
      }
    }
    clearSelection();
    for (const [id, it] of hit) selection.set(id, it);
  }
  function lassoUp() {
    clearInterval(autoScroll);
    // A click on the ground (no drag) without a modifier clears the selection.
    if (lasso && !lassoMoved && lassoBase && !lassoBase.size && selection.size) clearSelection();
    lasso = null;
    lassoBase = null;
  }

  function loaded(ev: Event) {
    (ev.currentTarget as HTMLImageElement).classList.add('in');
  }
</script>

<div class="gwrap" class:selecting>
  <div class="gscroll" bind:this={scroller} bind:clientWidth={width} bind:clientHeight={vh} onscroll={onscroll} onwheel={wheel} onpointerdown={lassoDown} onpointermove={lassoMove} onpointerup={lassoUp} onpointercancel={lassoUp} role="presentation">
    <div class="gcanvas" bind:this={canvas} style:height="{total}px">
      {#if lasso}<div class="lasso" style:left="{Math.min(lasso.x0, lasso.x1)}px" style:top="{Math.min(lasso.y0, lasso.y1)}px" style:width="{Math.abs(lasso.x1 - lasso.x0)}px" style:height="{Math.abs(lasso.y1 - lasso.y0)}px"></div>{/if}
      {#if top}<div bind:this={topEl}>{@render top()}</div>{/if}
      {#each shown as b (b.g.key)}
        {#if headers}
          <h2 class="dayh" style:top="{b.top}px">
            {b.g.label}{#if b.g.meta}<span class="meta num">{b.g.meta}</span>{/if}
            {#if b.g.items?.length}
              {@const all = dayAll(b.g)}
              <button class="tbtn" type="button" onclick={() => selectAll(b.g.items!, !all)}>{all ? 'Unselect day' : 'Select day'}</button>
            {/if}
          </h2>
        {/if}
        {#if b.boxes && b.g.items}
          {#each b.g.items as e (e.id)}
            {@const box = b.boxes.get(e.id)}
            {#if box && b.top + box.y + box.h > range.from && b.top + box.y < range.to}
              {@const sel = selection.has(e.id)}
              {@const url = previewUrl(e, previewSize(box.w, box.h, dpr, GRID_SIZES))}
              {@const tag = badge(e.kind, e.name, e.media?.duration)}
              {@const a = e.annotations}
              <div class="cell" class:sel class:dropl={dropAt?.id === e.id && !dropAt.after} class:dropr={dropAt?.id === e.id && dropAt.after} data-id={e.id} draggable={onreorder ? 'true' : undefined} ondragstart={(ev) => dragstart(ev, e)} ondragover={(ev) => dragover(ev, e)} ondrop={drop} ondragend={dragend} role="listitem" style:left="{box.x}px" style:top="{b.top + box.y}px" style:width="{box.w}px" style:height="{box.h}px" style:background-color={sel ? undefined : e.media?.color}>
                <div class="ph">
                  {#if url}<img src={url} alt="" decoding="async" loading="lazy" draggable="false" onload={loaded} />{/if}
                </div>
                <button class="open" type="button" aria-label={e.name} aria-pressed={selecting ? sel : undefined} onclick={(ev) => cellClick(ev, e)} onkeydown={(ev) => cellKey(ev, e)}></button>
                <button class="chk" type="button" tabindex="-1" aria-label={(sel ? 'Unselect ' : 'Select ') + e.name} onclick={(ev) => chkClick(ev, e)}><Icon name="check" size={12} stroke={3} /></button>
                {#if canAnnotate}
                  {@const fav = !!e.annotations?.favourite}
                  <button class="heart" class:on={fav} type="button" tabindex="-1" aria-label={fav ? 'Remove from favourites' : 'Favourite'} onclick={(ev) => { ev.stopPropagation(); void annotate([e], { favourite: !fav }, { quiet: true }); }}>
                    <svg class="i" viewBox="0 0 24 24" aria-hidden="true"><path class="du" d={ic.heart} style:fill-opacity={fav ? 1 : undefined} /><path d={ic.heart} /></svg>
                  </button>
                {/if}
                {#if tag || a?.rating || a?.label || a?.flag || e.albums || e.item?.caption}
                  <div class="cmeta">
                    {#if tag}<span class="pill">{tag}</span>{/if}
                    {#if a?.flag === 1}<span class="flag" title="Picked"><svg viewBox="0 0 24 24" aria-label="Picked" role="img"><path d={ic.flag} /></svg></span>{/if}
                    {#if a?.flag === -1}<span class="flag rej" title="Rejected"><svg viewBox="0 0 24 24" aria-label="Rejected" role="img"><path d={ic.flag} /><path d="M8.5 6.5l3.5 3M12 6.5l-3.5 3" /></svg></span>{/if}
                    {#if e.albums && box.w >= 90}<span class="pill alb" title="In {e.albums} {e.albums === 1 ? 'album' : 'albums'}"><svg viewBox="0 0 24 24" aria-hidden="true"><path d={ic.albums} /></svg>{e.albums}</span>{/if}
                    {#if e.item?.caption && box.w >= 120}<span class="cap ell" title={e.item.caption}>{e.item.caption}</span>{/if}
                    <span class="grow"></span>
                    {#if a?.label}<span class="ldot" style:background={labelColor(a.label)} title={labelName(a.label)}></span>{/if}
                    {#if a?.rating}
                      <span class="stars" aria-label="{a.rating} stars" role="img">{#each { length: a.rating } as _, k (k)}<svg viewBox="0 0 24 24" aria-hidden="true"><path d={ic.star} /></svg>{/each}</span>
                    {/if}
                  </div>
                {/if}
              </div>
            {/if}
          {/each}
        {:else if !b.g.items}
          <div class="dayph" style:top="{b.top + header}px" style:height="{Math.max(0, b.height - header - GAP * 2)}px" aria-hidden="true"></div>
        {/if}
      {/each}
    </div>
    {#if busy}<div class="gbusy"><span class="spinner"></span></div>{/if}
  </div>
  {#if scrubber && groups.length > 1}
    <Scrubber {groups} {blocks} {scrollTop} {vh} total={total} onjump={scrollToGroup} />
  {/if}
</div>

<style>
  .lasso {
    position: absolute;
    z-index: 6;
    border: 1px solid rgba(var(--accent-rgb), 0.9);
    background: rgba(var(--accent-rgb), 0.12);
    border-radius: 2px;
    pointer-events: none;
  }
  .cell.dropl,
  .cell.dropr {
    overflow: visible;
    contain: none;
  }
  .cell.dropl::after,
  .cell.dropr::after {
    content: '';
    position: absolute;
    top: -2px;
    bottom: -2px;
    width: 3px;
    border-radius: 2px;
    background: var(--accent);
    z-index: 4;
  }
  .cell.dropl::after {
    left: -4px;
  }
  .cell.dropr::after {
    right: -4px;
  }
  .heart {
    position: absolute;
    right: 6px;
    top: 6px;
    z-index: 3;
    width: 24px;
    height: 24px;
    border: 0;
    background: none;
    color: #fff;
    opacity: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    filter: drop-shadow(0 1px 2px rgba(0, 0, 0, 0.5));
    transition: opacity var(--fast);
  }
  :global(.cell:hover) .heart,
  .heart.on {
    opacity: 1;
  }
  .heart.on {
    color: #ff6b8a;
  }
  .cmeta .stars {
    display: flex;
    gap: 1px;
    filter: drop-shadow(0 1px 2px rgba(0, 0, 0, 0.6));
  }
  .cmeta .stars svg {
    width: 11px;
    height: 11px;
    fill: #f5f5f7;
  }
  .ldot {
    width: 8px;
    height: 8px;
    border-radius: 4px;
    box-shadow: 0 0 0 1.5px rgba(0, 0, 0, 0.4);
    flex: none;
  }
  .flag {
    width: 18px;
    height: 18px;
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.55);
    display: flex;
    align-items: center;
    justify-content: center;
    color: #f5f5f7;
  }
  .flag.rej {
    color: var(--danger-text);
  }
  .flag svg,
  .alb svg {
    width: 12px;
    height: 12px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .alb {
    gap: 3px;
  }
  .cap {
    font-size: 10.5px;
    color: #f5f5f7;
    text-shadow: 0 1px 2px rgba(0, 0, 0, 0.8);
    min-width: 0;
  }
  .dayph {
    position: absolute;
    left: 16px;
    right: 16px;
    border-radius: 4px;
    background: repeating-linear-gradient(90deg, rgba(255, 255, 255, 0.025) 0 22%, transparent 22% 23%);
  }
  .gbusy {
    display: flex;
    justify-content: center;
    padding: 16px 0 24px;
  }
</style>

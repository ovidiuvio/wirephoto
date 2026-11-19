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
  import { extend, selection, selectAll, toggle } from '../lib/selection.svelte';
  import { setRowHeight, ui } from '../lib/ui.svelte';

  let {
    groups,
    onneed,
    onnearend,
    onopen,
    top,
    scrubber = true,
    headers = true,
    busy = false,
  }: {
    groups: GridGroup[];
    onneed?: (key: string) => void;
    onnearend?: () => void;
    onopen: (e: Entry, order: Entry[]) => void;
    top?: Snippet;
    scrubber?: boolean;
    headers?: boolean;
    busy?: boolean;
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

  function loaded(ev: Event) {
    (ev.currentTarget as HTMLImageElement).classList.add('in');
  }
</script>

<div class="gwrap" class:selecting>
  <div class="gscroll" bind:this={scroller} bind:clientWidth={width} bind:clientHeight={vh} onscroll={onscroll} onwheel={wheel}>
    <div class="gcanvas" style:height="{total}px">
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
              <div class="cell" class:sel data-id={e.id} style:left="{box.x}px" style:top="{b.top + box.y}px" style:width="{box.w}px" style:height="{box.h}px" style:background-color={sel ? undefined : e.media?.color}>
                <div class="ph">
                  {#if url}<img src={url} alt="" decoding="async" loading="lazy" draggable="false" onload={loaded} />{/if}
                </div>
                <button class="open" type="button" aria-label={e.name} aria-pressed={selecting ? sel : undefined} onclick={(ev) => cellClick(ev, e)} onkeydown={(ev) => cellKey(ev, e)}></button>
                <button class="chk" type="button" tabindex="-1" aria-label={(sel ? 'Unselect ' : 'Select ') + e.name} onclick={(ev) => chkClick(ev, e)}><Icon name="check" size={12} stroke={3} /></button>
                {#if tag}<div class="cmeta"><span class="pill">{tag}</span></div>{/if}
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

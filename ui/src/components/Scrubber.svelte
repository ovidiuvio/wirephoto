<script lang="ts">
  // The scrubber (2.7): years and months down the right, placed by their photo counts, so a drag to 2014 jumps
  // there at once. Marks closer than 16 px are dropped unless the year changes.
  import type { GridGroup } from './PhotoGrid.svelte';
  import { monthLong, monthShort } from '../lib/format';

  let {
    groups,
    blocks,
    scrollTop,
    vh,
    total,
    onjump,
  }: {
    groups: GridGroup[];
    blocks: { g: GridGroup; top: number; height: number }[];
    scrollTop: number;
    vh: number;
    total: number;
    onjump: (key: string, within?: number) => void;
  } = $props();

  let h = $state(0);
  let drag = $state<{ y: number; label: string } | null>(null);

  // Each group's share of the photos, cumulative: where it sits on the scrubber.
  const pos = $derived.by(() => {
    const sum = groups.reduce((n, g) => n + Math.max(1, g.count), 0) || 1;
    let acc = 0;
    return groups.map((g) => {
      const at = acc / sum;
      acc += Math.max(1, g.count);
      return { g, at, size: Math.max(1, g.count) / sum };
    });
  });

  const marks = $derived.by(() => {
    const out: { y: number; label: string; year: boolean }[] = [];
    let lastMonth = '';
    let lastYear = '';
    for (const p of pos) {
      const k = p.g.key;
      if (!/^\d{4}-\d{2}/.test(k)) continue;
      const year = k.slice(0, 4);
      const month = k.slice(0, 7);
      if (month === lastMonth) continue;
      lastMonth = month;
      const y = Math.max(8, Math.min(h - 8, p.at * h));
      const isYear = year !== lastYear;
      lastYear = year;
      const prev = out[out.length - 1];
      if (prev && y - prev.y < 16) {
        if (!isYear) continue;
        // A new year wins over a month just above it.
        if (!prev.year) out.pop();
        else if (y - prev.y < 12) continue;
      }
      out.push({ y, label: isYear ? year : monthShort(+year, +k.slice(5, 7)), year: isYear });
    }
    return out;
  });

  // The thumb: where the top of the screen is, in photo counts.
  const thumb = $derived.by(() => {
    if (!blocks.length || !h) return 0;
    if (scrollTop + vh >= total - 2) return h;
    let i = blocks.findIndex((b) => b.top + b.height > scrollTop);
    if (i < 0) i = blocks.length - 1;
    const b = blocks[i];
    const within = Math.max(0, Math.min(1, (scrollTop - b.top) / Math.max(1, b.height)));
    const p = pos[i];
    return p ? (p.at + within * p.size) * h : 0;
  });

  function at(y: number) {
    const f = Math.max(0, Math.min(0.99999, y / Math.max(1, h)));
    let i = pos.findIndex((p) => p.at + p.size > f);
    if (i < 0) i = pos.length - 1;
    const p = pos[i];
    return { key: p.g.key, within: (f - p.at) / p.size, g: p.g };
  }

  function label(k: string, fallback: string) {
    return /^\d{4}-\d{2}/.test(k) ? monthLong(+k.slice(0, 4), +k.slice(5, 7)) : fallback;
  }

  function move(e: PointerEvent) {
    const el = e.currentTarget as HTMLElement;
    const y = e.clientY - el.getBoundingClientRect().top;
    const t = at(y);
    drag = { y: Math.max(0, Math.min(h, y)), label: label(t.key, t.g.label) };
    onjump(t.key, t.within);
  }

  function down(e: PointerEvent) {
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    move(e);
  }
</script>

<div
  class="scrub"
  bind:clientHeight={h}
  role="scrollbar"
  aria-orientation="vertical"
  aria-controls="grid"
  aria-valuenow={Math.round((100 * thumb) / Math.max(1, h))}
  aria-label="Jump to a date"
  tabindex="-1"
  onpointerdown={down}
  onpointermove={(e) => { if (drag) move(e); }}
  onpointerup={() => (drag = null)}
  onpointercancel={() => (drag = null)}
>
  {#each marks as m (m.y + m.label)}
    <span class="mk" class:yr={m.year} style:top="{m.y}px">{m.label}</span>
  {/each}
  <span class="thumb" style:top="{drag ? drag.y : thumb}px"></span>
  {#if drag}<span class="bubble" style:top="{drag.y}px">{drag.label}</span>{/if}
</div>

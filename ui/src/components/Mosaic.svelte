<script lang="ts">
  // An album card's picture (1.5): its cover, or a mosaic of up to four of its photos when it has several, read
  // when the card comes into view (GET /v1/collections/{id}/items?limit=4).
  import Icon from './Icon.svelte';
  import { api, previewUrl, type Collection, type Entry } from '../lib/api';
  import { focusPos } from '../lib/organise.svelte';

  let { c }: { c: Collection } = $props();

  let box: HTMLDivElement | undefined = $state();
  let photos = $state<Entry[] | null>(null);

  $effect(() => {
    if (!box || photos || c.kind === 'set' || c.count < 2) return;
    const io = new IntersectionObserver((seen) => {
      if (!seen.some((s) => s.isIntersecting)) return;
      io.disconnect();
      api.items(c.id, { limit: 4 }).then((r) => (photos = r.items.filter((e) => e.urls?.preview)), () => (photos = []));
    }, { rootMargin: '200px' });
    io.observe(box);
    return () => io.disconnect();
  });

  const cover = $derived(c.cover?.preview?.replace('{size}', '640') || null);
  // The cover first, then the others, four at most.
  const tiles = $derived.by(() => {
    const rest = (photos || []).filter((e) => e.id !== c.cover?.id).map((e) => ({ id: e.id, url: previewUrl(e, 320), color: e.media?.color || null, focus: null as unknown }));
    const first = cover ? [{ id: c.cover!.id, url: cover, color: c.cover?.color || null, focus: c.cover?.focus }] : [];
    const all = [...first, ...rest].slice(0, 4);
    return all.length >= 3 ? all : all.slice(0, 1);
  });
</script>

<div class="mos" class:three={tiles.length === 3} class:four={tiles.length === 4} bind:this={box} style:background-color={c.cover?.color || undefined}>
  {#each tiles as t, k (t.id)}
    <div class="t" style:background-color={t.color}>{#if t.url}<img src={t.url} alt="" loading="lazy" style:object-position={k === 0 ? focusPos(t.focus) : undefined} />{/if}</div>
  {:else}
    <span class="noc"><Icon name={c.kind === 'smart' ? 'smart' : c.kind === 'set' ? 'folder' : 'albums'} size={20} /></span>
  {/each}
</div>

<style>
  .mos {
    aspect-ratio: 4 / 3;
    border-radius: 6px;
    overflow: hidden;
    background: var(--bg-tertiary);
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.05);
    display: grid;
    gap: 2px;
    transition: transform var(--medium), box-shadow var(--medium);
  }
  .mos.three {
    grid-template-columns: 2fr 1fr;
    grid-template-rows: 1fr 1fr;
  }
  .mos.three .t:first-child {
    grid-row: span 2;
  }
  .mos.four {
    grid-template-columns: 1fr 1fr;
    grid-template-rows: 1fr 1fr;
  }
  .t {
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .noc {
    color: var(--text-3);
    display: flex;
    align-items: center;
    justify-content: center;
  }
</style>

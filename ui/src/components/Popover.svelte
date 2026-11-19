<script lang="ts">
  // A menu under a button: opens on click, closes on a click outside, Esc, or a pick.
  import type { Snippet } from 'svelte';

  let { button, children, align = 'left', width = 220 }: { button: Snippet<[{ toggle: () => void; open: boolean }]>; children: Snippet<[{ close: () => void }]>; align?: 'left' | 'right'; width?: number } = $props();

  let open = $state(false);
  let box: HTMLSpanElement | undefined = $state();
  const toggle = () => (open = !open);
  const close = () => (open = false);

  function down(e: MouseEvent) {
    if (open && box && !box.contains(e.target as Node)) close();
  }
  function key(e: KeyboardEvent) {
    if (open && e.key === 'Escape') {
      e.stopPropagation();
      close();
    }
  }
</script>

<svelte:document onmousedown={down} onkeydown={key} />

<span class="pop" bind:this={box}>
  {@render button({ toggle, open })}
  {#if open}
    <div class="menu" role="menu" style:min-width="{width}px" style:left={align === 'left' ? '0' : 'auto'} style:right={align === 'right' ? '0' : 'auto'} style:top="calc(100% + 4px)">
      {@render children({ close })}
    </div>
  {/if}
</span>

<style>
  .pop {
    position: relative;
    display: inline-flex;
  }
</style>

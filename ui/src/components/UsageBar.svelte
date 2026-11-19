<script lang="ts">
  // A usage bar (1.12.1): used of the quota; amber over 90 %, red over it. Without a quota, just what is used.
  import { bytes, pct } from '../lib/format';
  let { used, quota, trash = 0, compact = false }: { used: number; quota?: number | null; trash?: number; compact?: boolean } = $props();
  const p = $derived(quota ? pct(used, quota) : 0);
  const over = $derived(!!quota && used > quota);
</script>

<div class="ub" class:compact>
  {#if quota}
    <div class="track" class:warn={p >= 90 && !over} class:over><i style:width="{Math.min(100, p)}%"></i></div>
  {/if}
  <span class="num t2">{bytes(used)}{quota ? ' of ' + bytes(quota) + ' · ' + (over ? 'over the quota' : p + '%') : ' · no quota'}{trash ? ' · ' + bytes(trash) + ' in the trash' : ''}</span>
</div>

<style>
  .ub {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    font-size: 11px;
  }
  .ub .track {
    height: 5px;
  }
  .compact .track {
    height: 3px;
  }
  .over > i {
    background: var(--error);
  }
  span {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>

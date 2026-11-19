<script lang="ts">
  // Rating stars (2.6): 12 px, #f5f5f7 set, #3a3a3c unset; clickable when `onset` is given (click the set star to clear).
  import { ic } from '../lib/icons';
  let { value, size = 12, onset, all = false }: { value: number; size?: number; onset?: (n: number) => void; all?: boolean } = $props();
</script>

<span class="stars" class:edit={!!onset} role={onset ? 'radiogroup' : 'img'} aria-label={onset ? 'Rating' : value + ' stars'}>
  {#each [1, 2, 3, 4, 5] as n (n)}
    {#if onset}
      <button type="button" role="radio" aria-checked={value === n} aria-label="{n} {n === 1 ? 'star' : 'stars'} ({n})" class:on={n <= value} onclick={() => onset(value === n ? 0 : n)}>
        <svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true"><path d={ic.star} /></svg>
      </button>
    {:else if all || n <= value}
      <svg viewBox="0 0 24 24" width={size} height={size} class:off={n > value} aria-hidden="true"><path d={ic.star} /></svg>
    {/if}
  {/each}
</span>

<style>
  .stars {
    display: inline-flex;
    gap: 1px;
    align-items: center;
  }
  svg {
    fill: #f5f5f7;
    display: block;
  }
  svg.off {
    fill: #3a3a3c;
  }
  .edit {
    gap: 2px;
  }
  button {
    width: 26px;
    height: 26px;
    border: 0;
    background: none;
    padding: 0;
    border-radius: 4px;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  button svg {
    fill: #3a3a3c;
  }
  button.on svg {
    fill: #f5f5f7;
  }
  button:hover {
    background: var(--surface-hover);
  }
</style>

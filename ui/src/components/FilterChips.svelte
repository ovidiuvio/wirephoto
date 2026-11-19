<script lang="ts">
  // Filters on the grid (1.3, proposal 6.3): rating, flag, colour label, favourites and a keyword, kept in the URL
  // (?rating=>=4&flag=pick&label=red&favourite=true&keyword=Travel/Portugal), so a filtered view can be linked to.
  import Icon from './Icon.svelte';
  import Popover from './Popover.svelte';
  import { router, setQuery } from '../lib/router.svelte';
  import { LABELS, labelColor, labelName } from '../lib/organise.svelte';
  import { feature } from '../lib/session.svelte';

  const q = $derived(router.page.query);
  const rating = $derived(q.get('rating') || '');
  const flag = $derived(q.get('flag') || '');
  const label = $derived(q.get('label') || '');
  const fav = $derived(q.get('favourite') === 'true');
  const keyword = $derived(q.get('keyword') || '');
  const any = $derived(!!(rating || flag || label || fav || keyword));

  const ratingText = $derived(!rating ? 'Any rating' : rating === '0' ? 'Unrated' : rating.startsWith('>=') ? '★ ' + rating.slice(2) + ' and up' : '★ ' + rating);
  const flagText = $derived(flag === 'pick' ? 'Picked' : flag === 'reject' ? 'Rejected' : flag === 'none' ? 'Unflagged' : 'Any flag');
</script>

{#if feature('annotations')}
  <div class="chips">
    <Popover width={180}>
      {#snippet button({ toggle, open })}
        <button class="chip" class:on={!!rating} type="button" aria-haspopup="menu" aria-expanded={open} onclick={toggle}><Icon name="star" size={14} /><span class="hide-n">{ratingText}</span></button>
      {/snippet}
      {#snippet children({ close })}
        <button class="mi" type="button" onclick={() => { close(); setQuery({ rating: null }); }}>Any rating</button>
        {#each [5, 4, 3, 2, 1] as n (n)}
          <button class="mi" type="button" onclick={() => { close(); setQuery({ rating: n === 5 ? '5' : '>=' + n }); }}>{'★'.repeat(n)}{n < 5 ? ' and up' : ''}</button>
        {/each}
        <button class="mi" type="button" onclick={() => { close(); setQuery({ rating: '0' }); }}>Unrated</button>
      {/snippet}
    </Popover>
    <Popover width={160}>
      {#snippet button({ toggle, open })}
        <button class="chip" class:on={!!flag} type="button" aria-haspopup="menu" aria-expanded={open} onclick={toggle}><Icon name="flag" size={14} /><span class="hide-n">{flagText}</span></button>
      {/snippet}
      {#snippet children({ close })}
        <button class="mi" type="button" onclick={() => { close(); setQuery({ flag: null }); }}>Any flag</button>
        <button class="mi" type="button" onclick={() => { close(); setQuery({ flag: 'pick' }); }}>Picked</button>
        <button class="mi" type="button" onclick={() => { close(); setQuery({ flag: 'reject' }); }}>Rejected</button>
        <button class="mi" type="button" onclick={() => { close(); setQuery({ flag: 'none' }); }}>Unflagged</button>
      {/snippet}
    </Popover>
    <Popover width={160}>
      {#snippet button({ toggle, open })}
        <button class="chip" class:on={!!label} type="button" aria-haspopup="menu" aria-expanded={open} aria-label="Colour label" onclick={toggle}>
          {#if label}<span class="ldot" style:background={labelColor(label)}></span><span class="hide-n">{labelName(label)}</span>{:else}<Icon name="tag" size={14} /><span class="hide-n">Any label</span>{/if}
        </button>
      {/snippet}
      {#snippet children({ close })}
        <button class="mi" type="button" onclick={() => { close(); setQuery({ label: null }); }}>Any label</button>
        {#each LABELS as l (l.id)}
          <button class="mi" type="button" onclick={() => { close(); setQuery({ label: l.id }); }}><span class="ldot" style:background={l.color}></span>{l.name}</button>
        {/each}
        <button class="mi" type="button" onclick={() => { close(); setQuery({ label: 'none' }); }}>No label</button>
      {/snippet}
    </Popover>
    <button class="chip" class:on={fav} type="button" aria-pressed={fav} title="Your favourites" onclick={() => setQuery({ favourite: fav ? null : 'true' })}><Icon name="heart" size={14} duo={fav} /><span class="hide-n">Favourites</span></button>
    {#if keyword}
      <span class="chip on"><Icon name="tag" size={14} />{keyword.split('/').join(' › ')}<button class="x" type="button" aria-label="Clear the keyword" onclick={() => setQuery({ keyword: null })}><Icon name="x" size={12} /></button></span>
    {/if}
    {#if any}<button class="tbtn" type="button" onclick={() => setQuery({ rating: null, flag: null, label: null, favourite: null, keyword: null })}>Clear</button>{/if}
  </div>
{/if}

<style>
  .chips {
    display: flex;
    gap: 6px;
    align-items: center;
    min-width: 0;
  }
  .ldot {
    width: 10px;
    height: 10px;
    border-radius: 5px;
    flex: none;
  }
  .x {
    border: 0;
    background: none;
    color: inherit;
    padding: 0;
    display: flex;
    margin-left: 2px;
  }
  @media (max-width: 1280px) {
    .hide-n {
      display: none;
    }
    .chip:has(.ldot) .hide-n {
      display: inline;
    }
  }
  @media (max-width: 767px) {
    .chips {
      display: none;
    }
  }
</style>

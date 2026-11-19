<script lang="ts">
  import Icon from './Icon.svelte';
  import TreeNode from './TreeNode.svelte';
  import type { Entry } from '../lib/api';
  import { compact } from '../lib/format';
  import { children, open, toggleOpen } from '../lib/tree.svelte';

  let { entry, depth, selected, href }: { entry: Entry; depth: number; selected: string | null; href: (e: Entry) => string } = $props();

  const kids = $derived(children.get(entry.id));
  const isOpen = $derived(open.has(entry.id));
  const leaf = $derived(entry.counts ? entry.counts.folders === 0 : Array.isArray(kids) && kids.length === 0);
</script>

<div class="row" class:sel={selected === entry.id} style:padding-left="{8 + depth * 16}px">
  <button class="chev" type="button" tabindex="-1" aria-label={isOpen ? 'Close' : 'Open'} style:visibility={leaf ? 'hidden' : undefined} onclick={(e) => { e.preventDefault(); e.stopPropagation(); toggleOpen(entry.id); }}>
    <Icon name={isOpen ? 'chevD' : 'chevR'} size={12} />
  </button>
  <a class="rlink" href={href(entry)} title={entry.path} aria-current={selected === entry.id ? 'page' : undefined}>
    <Icon name="folder" />
    <span class="ell">{entry.name}</span>
    {#if entry.counts?.files}<span class="cnt">{compact(entry.counts.files)}</span>{/if}
  </a>
</div>
{#if isOpen}
  {#if kids === 'loading'}
    <div class="row" style:padding-left="{32 + depth * 16}px"><span class="t3">Reading…</span></div>
  {:else if kids === 'error'}
    <div class="row" style:padding-left="{32 + depth * 16}px"><span class="err-text">Could not be read</span></div>
  {:else if kids}
    {#each kids as k (k.id)}
      <TreeNode entry={k} depth={depth + 1} {selected} {href} />
    {/each}
  {/if}
{/if}

<script lang="ts">
  // The selection bar (1.3): replaces the bar's centre while photos are selected. Albums, sharing and annotations join
  // it when the server has them.
  import Icon from './Icon.svelte';
  import { clear, selection } from '../lib/selection.svelte';
  import { download, trash } from '../lib/actions';
  import { n } from '../lib/format';
  import { router } from '../lib/router.svelte';
  import type { Entry } from '../lib/api';

  let { ongone, onundo }: { ongone?: (ids: Set<string>) => void; onundo?: (back: Entry[]) => void } = $props();

  const list = $derived([...selection.values()]);

  async function toTrash() {
    const picked = list;
    await trash(
      picked,
      (gone) => {
        for (const id of gone) selection.delete(id);
        ongone?.(gone);
      },
      onundo,
    );
  }

  function key(e: KeyboardEvent) {
    if (router.route.parts[0] === 'photo') return;
    const t = e.target as HTMLElement;
    if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable)) return;
    if (e.key === 'Escape' && selection.size && !document.querySelector('.ov')) {
      clear();
      e.preventDefault();
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && selection.size && !document.querySelector('.ov')) {
      e.preventDefault();
      void toTrash();
    }
  }
</script>

<svelte:window onkeydown={key} />

<div class="bar selbar" role="toolbar" aria-label="Selection">
  <button class="ibtn" type="button" aria-label="Clear the selection (Esc)" onclick={clear}><Icon name="x" /></button>
  <span class="ttl num">{n(selection.size)} selected</span>
  <span class="grow"></span>
  <button class="btn sm" type="button" onclick={() => download(list)}><Icon name="download" size={14} />Download</button>
  <button class="btn sm ghost danger" type="button" aria-label="Move to trash (Delete)" title="Move to trash (Delete)" onclick={toTrash}><Icon name="trash" size={14} /></button>
</div>

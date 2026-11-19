<script lang="ts">
  // A folder picker over the libraries this person may write (uploads, an album's landing folder, one's upload
  // folder): a library, then folders one level at a time with breadcrumbs. `value` is the folder chosen (the one shown).
  import { untrack } from 'svelte';
  import Icon from './Icon.svelte';
  import { api, type Entry } from '../lib/api';
  import { libraryById, writable } from '../lib/session.svelte';
  import { fail } from '../lib/toast.svelte';

  let { value = $bindable(null), start = null }: { value?: Entry | null; start?: string | null } = $props();

  const libs = writable().filter((l) => !l.virtual);
  let lib = $state<string>(libs[0]?.id || '');
  let kids = $state<Entry[] | null>(null);
  let trail = $state<Entry[]>([]);
  let seq = 0;

  async function browse(id: string, path: Entry[]) {
    const my = ++seq;
    kids = null;
    try {
      const [e, list] = await Promise.all([api.entry(id), api.entriesAll({ parent: id, kind: 'folder', sort: 'name' })]);
      if (my !== seq) return;
      value = e;
      trail = path;
      kids = list.filter((k) => !k.trashed);
    } catch (err) {
      fail('Could not read the folder', err);
      kids = [];
    }
  }

  // Start at a given folder (its ancestors become the breadcrumbs), else at the first library's top.
  async function open(id: string) {
    try {
      const chain: Entry[] = [];
      let cur = await api.entry(id);
      const target = cur;
      for (let g = 0; cur.parent && g < 64; g++) {
        cur = await api.entry(cur.parent);
        chain.unshift(cur);
      }
      lib = target.library;
      await browse(target.id, chain);
    } catch {
      const l = libraryById(lib);
      if (l) await browse(l.root, []);
    }
  }

  untrack(() => {
    if (start) void open(start);
    else if (libs[0]) void browse(libs[0].root, []);
  });

  function pickLib() {
    const l = libraryById(lib);
    if (l) void browse(l.root, []);
  }

  const nameOf = (e: Entry) => (e.parent ? e.name : libraryById(e.library)?.name || e.name);
</script>

<div class="picker">
  <div style="display: flex; gap: 8px; align-items: center; min-width: 0">
    <select class="sel-f" bind:value={lib} aria-label="Library" onchange={pickLib}>
      {#each libs as l (l.id)}<option value={l.id}>{l.name}</option>{/each}
    </select>
    <div class="crumbs grow" style="font-size: 12px; overflow: hidden">
      {#each trail as c, k (c.id)}
        <button class="linkish" type="button" onclick={() => browse(c.id, trail.slice(0, k))}>{nameOf(c)}</button><span class="sepdot">›</span>
      {/each}
      {#if value}<b class="ell">{nameOf(value)}</b>{/if}
    </div>
  </div>
  <div class="pick">
    {#if !libs.length}
      <div class="row t3">You may not write to any library.</div>
    {:else if kids === null}
      <div class="row"><span class="spinner"></span></div>
    {:else if !kids.length}
      <div class="row t3">No folders in here: this one is chosen.</div>
    {:else}
      {#each kids as k (k.id)}
        <button class="row" type="button" onclick={() => browse(k.id, value ? [...trail, value] : trail)}><Icon name="folder" /><span class="ell">{k.name}</span><span class="cnt"><Icon name="chevR" size={12} /></span></button>
      {/each}
    {/if}
  </div>
</div>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .pick {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 200px;
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 4px;
  }
  .linkish {
    border: 0;
    background: none;
    padding: 0;
    color: var(--accent-hover);
    font-size: inherit;
    font-weight: 500;
    white-space: nowrap;
  }
  .linkish:hover {
    text-decoration: underline;
  }
</style>

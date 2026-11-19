<script lang="ts">
  // Keywords (proposal 6.3): the tree of keywords on the photos this person sees, with counts. A keyword opens a search
  // for it. Keywords are shared by everyone, so owners and admins rename or move them (every photo follows).
  import Icon from '../components/Icon.svelte';
  import Modal from '../components/Modal.svelte';
  import { api, type Keyword } from '../lib/api';
  import { n } from '../lib/format';
  import { isAdmin } from '../lib/session.svelte';
  import { fail, toast } from '../lib/toast.svelte';
  import { ui } from '../lib/ui.svelte';

  let items = $state<Keyword[] | null>(null);
  let error = $state<string | null>(null);
  let filter = $state('');
  let closed = $state<Record<number, boolean>>({});

  async function load() {
    try {
      items = (await api.keywords()).items;
    } catch (e) {
      error = (e as Error).message;
      items = [];
    }
  }
  void load();

  $effect(() => {
    ui.scope = { name: 'Keywords', count: items ? n(items.length) + ' keywords' : '' };
  });

  const byParent = $derived.by(() => {
    const m = new Map<number | null, Keyword[]>();
    for (const k of items || []) {
      const p = k.parent ?? null;
      if (!m.has(p)) m.set(p, []);
      m.get(p)!.push(k);
    }
    return m;
  });
  const pathOf = (k: Keyword): string[] => {
    const out: string[] = [];
    let cur: Keyword | undefined = k;
    for (let g = 0; cur && g < 32; g++) {
      out.unshift(cur.name);
      cur = cur.parent === null ? undefined : (items || []).find((x) => x.id === cur!.parent);
    }
    return out;
  };
  const matches = $derived(filter.trim() ? (items || []).filter((k) => k.name.toLowerCase().includes(filter.trim().toLowerCase())) : null);
  const total = (k: Keyword): number => k.count + (byParent.get(k.id) || []).reduce((s, c) => s + total(c), 0);
  const href = (k: Keyword) => '/search?q=' + encodeURIComponent('keyword:"' + pathOf(k).join('/') + '"');

  let edit = $state<null | { k: Keyword; name: string; parent: string; busy: boolean; error: string }>(null);
  async function save(e: Event) {
    e.preventDefault();
    if (!edit) return;
    edit.busy = true;
    try {
      const b: { name?: string; parent?: number | null } = {};
      if (edit.name.trim() !== edit.k.name) b.name = edit.name.trim();
      const p = edit.parent === '' ? null : +edit.parent;
      if (p !== (edit.k.parent ?? null)) b.parent = p;
      await api.updateKeyword(edit.k.id, b);
      const was = pathOf(edit.k).join(' › ');
      edit = null;
      await load();
      toast({ title: 'Changed “' + was + '”', message: 'Every photo with it follows; a keyword of the same name there is merged into.' });
    } catch (err) {
      if (edit) {
        edit.busy = false;
        edit.error = (err as Error).message;
      }
    }
  }
  // Where a keyword may move: anywhere but under itself.
  const under = (k: Keyword, x: Keyword): boolean => {
    for (let cur: Keyword | undefined = x, g = 0; cur && g < 32; g++) {
      if (cur.id === k.id) return true;
      cur = cur.parent === null ? undefined : (items || []).find((y) => y.id === cur!.parent);
    }
    return false;
  };
</script>

{#snippet node(k: Keyword, depth: number)}
  {@const kids = byParent.get(k.id) || []}
  <div class="krow" style:padding-left="{8 + depth * 18}px">
    {#if kids.length}
      <button class="chev" type="button" aria-label={closed[k.id] ? 'Open' : 'Close'} onclick={() => (closed[k.id] = !closed[k.id])}><Icon name={closed[k.id] ? 'chevR' : 'chevD'} size={12} /></button>
    {:else}<span class="chev"></span>{/if}
    <a class="kn" href={href(k)}><Icon name="tag" size={14} /><span class="ell">{k.name}</span></a>
    <span class="cnt num">{n(k.count)}{kids.length ? ' · ' + n(total(k)) + ' with those below' : ''}</span>
    {#if isAdmin()}<button class="ibtn ed" type="button" aria-label="Rename or move {k.name}" onclick={() => (edit = { k, name: k.name, parent: k.parent === null ? '' : String(k.parent), busy: false, error: '' })}><Icon name="more" size={14} /></button>{/if}
  </div>
  {#if !closed[k.id]}{#each kids as c (c.id)}{@render node(c, depth + 1)}{/each}{/if}
{/snippet}

<div class="scroll">
  <div class="page">
    <div style="display: flex; gap: 12px; align-items: flex-start; flex-wrap: wrap">
      <div class="grow">
        <h1 class="h1">Keywords</h1>
        <p class="lead" style="margin: 0">On the photos you see, with how many carry each. A keyword opens its photos. Add them to a selection with K.</p>
      </div>
      <input class="inp" style="width: 220px" type="search" placeholder="Find a keyword" aria-label="Find a keyword" bind:value={filter} />
    </div>
    {#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
    <section class="card" style="padding: 6px">
      {#if items === null}
        <span class="spinner" style="margin: 12px"></span>
      {:else if matches}
        {#each matches as k (k.id)}
          <div class="krow"><span class="chev"></span><a class="kn" href={href(k)}><Icon name="tag" size={14} /><span class="ell">{pathOf(k).join(' › ')}</span></a><span class="cnt num">{n(k.count)}</span></div>
        {/each}
        {#if !matches.length}<p class="hint" style="padding: 10px">No keyword by that name.</p>{/if}
      {:else}
        {#each byParent.get(null) || [] as k (k.id)}{@render node(k, 0)}{/each}
        {#if !items.length}<p class="hint" style="padding: 10px">No keywords yet. Select photos and press K to add some.</p>{/if}
      {/if}
    </section>
  </div>
</div>

{#if edit}
  <Modal title="Keyword “{pathOf(edit.k).join(' › ')}”" onclose={() => (edit = null)}>
    <form style="display: contents" onsubmit={save}>
      <div class="field"><label for="kw-n">Name</label><input id="kw-n" class="inp" type="text" bind:value={edit.name} required /></div>
      <div class="field"><label for="kw-p">Under</label>
        <select id="kw-p" class="sel-f tall" bind:value={edit.parent}>
          <option value="">The top</option>
          {#each (items || []).filter((x) => !under(edit!.k, x)) as x (x.id)}<option value={String(x.id)}>{pathOf(x).join(' › ')}</option>{/each}
        </select>
      </div>
      <p class="hint" style="margin: 0">Keywords are everyone’s: this changes it on every photo that has it, for everyone.</p>
      {#if edit.error}<div class="note err"><Icon name="alert" /><span>{edit.error}</span></div>{/if}
      <div class="mfoot"><button class="btn" type="button" onclick={() => (edit = null)}>Cancel</button><button class="btn pri" type="submit" disabled={edit.busy || !edit.name.trim()}>Save</button></div>
    </form>
  </Modal>
{/if}

<style>
  .krow {
    height: 32px;
    display: flex;
    align-items: center;
    gap: 6px;
    padding-right: 6px;
    border-radius: 4px;
    font-size: 12.5px;
  }
  .krow:hover {
    background: var(--surface-hover);
  }
  .chev {
    width: 16px;
    height: 16px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 0;
    background: none;
    color: var(--text-3);
    padding: 0;
    flex: none;
  }
  .kn {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    color: var(--text-1);
  }
  .kn :global(.i) {
    color: var(--text-3);
  }
  .kn:hover {
    color: var(--accent-hover);
  }
  .cnt {
    margin-left: auto;
    font-size: 11px;
    color: var(--text-3);
    white-space: nowrap;
  }
  .ed {
    width: 24px;
    height: 24px;
    opacity: 0;
  }
  .krow:hover .ed,
  .ed:focus-visible {
    opacity: 1;
  }
</style>

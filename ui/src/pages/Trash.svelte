<script lang="ts">
  // The trash (1.11): what was deleted, per library, until the server removes it after the library's trashDays.
  // Restore puts it back where it was (a taken name gets the next free one). Nothing here deletes for good.
  import { untrack } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import { api, previewUrl, type Entry, type Library } from '../lib/api';
  import { bytes, fullDate, n, plural } from '../lib/format';
  import { restore } from '../lib/actions';
  import { session } from '../lib/session.svelte';
  import { onFilled } from '../lib/changes.svelte';
  import { ui } from '../lib/ui.svelte';

  let lists = $state<Record<string, Entry[] | 'loading' | { error: string }>>({});

  async function load(l: Library) {
    if (!lists[l.id]) lists[l.id] = 'loading';
    try {
      const items = await api.entriesAll({ library: l.id, trashed: true, sort: '-modified' });
      // A folder in the trash brings what it holds: show the folder, not each file in it.
      const ids = new Set(items.map((e) => e.id));
      lists[l.id] = items.filter((e) => e.trashed && !(e.parent && ids.has(e.parent)));
    } catch (e) {
      lists[l.id] = { error: (e as Error).message };
    }
  }

  $effect(() => {
    const libs = session.libraries;
    untrack(() => libs.forEach((l) => void load(l)));
  });

  $effect(() => onFilled(() => untrack(() => {
    for (const l of session.libraries) if (Array.isArray(lists[l.id])) void load(l);
  })));

  $effect(() => {
    const all = Object.values(lists).filter(Array.isArray) as Entry[][];
    ui.scope = { name: 'Trash', count: plural(all.reduce((s, x) => s + x.length, 0), 'item') };
  });

  let busy = $state<Set<string>>(new Set());

  async function put(l: Library, items: Entry[]) {
    busy = new Set([...busy, ...items.map((e) => e.id)]);
    const back = await restore(items);
    const now = lists[l.id];
    if (Array.isArray(now)) lists[l.id] = now.filter((e) => !back.has(e.id));
    busy = new Set([...busy].filter((id) => !items.some((e) => e.id === id)));
  }

  const kept = (l: Library) => (l.trashDays ? 'Kept ' + plural(l.trashDays, 'day') + ' after deletion, then removed by the server.' : 'Kept until removed by hand on the server.');
</script>

<div class="scroll">
  <div class="page">
    <div>
      <h1 class="h1">Trash</h1>
      <p class="lead" style="margin: 0">Deleted files and folders, until the server removes them. Restoring puts them back where they were; nothing in wirephoto deletes for good.</p>
    </div>
    {#each session.libraries as l (l.id)}
      {@const v = lists[l.id]}
      <section class="box">
        <h2>
          <Icon name="server" size={14} />{l.name}
          {#if Array.isArray(v) && v.length}
            <span class="t3 num" style="font-weight: 600; letter-spacing: 0; text-transform: none">· {plural(v.length, 'item')}</span>
            {#if l.access !== 'read' && !l.readOnly}<button class="tbtn" type="button" onclick={() => put(l, v)}>Restore all</button>{/if}
          {/if}
        </h2>
        <p class="hint" style="margin: -4px 0 8px">{kept(l)}</p>
        {#if v === 'loading' || v === undefined}
          <div class="hint"><span class="spinner" style="display: inline-block; vertical-align: -3px"></span></div>
        {:else if !Array.isArray(v)}
          <div class="note err"><Icon name="alert" /><span>{v.error}</span></div>
        {:else if !v.length}
          <p class="t3" style="font-size: 12px; margin: 4px 0">Nothing in the trash.</p>
        {:else}
          <div class="tbl-box">
            <table class="tbl">
              <thead><tr><th style="width: 44px"></th><th>Name</th><th class="hide-s">Was in</th><th class="r hide-s">Size</th><th class="hide-s">Changed</th><th></th></tr></thead>
              <tbody>
                {#each v as e (e.id)}
                  <tr>
                    <td>
                      {#if e.urls?.preview}
                        <img class="tthumb" src={previewUrl(e, 160)} alt="" loading="lazy" style:background-color={e.media?.color} />
                      {:else}
                        <span class="tthumb ticon"><Icon name={e.kind === 'folder' ? 'folder' : 'file'} size={14} /></span>
                      {/if}
                    </td>
                    <td><span class="ell" style="display: block; max-width: 280px">{e.name}</span>{#if e.counts}<span class="t3" style="font-size: 11px">{n(e.counts.files)} files</span>{/if}</td>
                    <td class="t2 hide-s"><span class="ell" style="display: block; max-width: 320px" title={e.path}>{e.path.split('/').slice(0, -1).join(' / ') || '/'}</span></td>
                    <td class="r t2 hide-s">{e.size ? bytes(e.size) : ''}</td>
                    <td class="t2 hide-s" style="white-space: nowrap">{fullDate(e.modified)}</td>
                    <td class="r">
                      {#if l.access !== 'read' && !l.readOnly}
                        <button class="btn sm" type="button" disabled={busy.has(e.id)} onclick={() => put(l, [e])}><Icon name="restore" size={14} />Restore</button>
                      {/if}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      </section>
    {/each}
    {#if !session.libraries.length}<p class="hint">No libraries.</p>{/if}
  </div>
</div>

<style>
  .tthumb {
    width: 32px;
    height: 32px;
    border-radius: 4px;
    object-fit: cover;
    display: block;
    background: var(--bg-tertiary);
  }
  .ticon {
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-3);
  }
</style>

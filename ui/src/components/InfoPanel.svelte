<script lang="ts">
  // The info panel (1.4): an entry's facts. Copies elsewhere (same SHA-256) are looked up across the libraries this
  // person reads. Ratings, flags, labels and albums come with annotations (phase 4).
  import Icon from './Icon.svelte';
  import { api, previewUrl, type Entry } from '../lib/api';
  import { bytes, fullDate, kindLabel } from '../lib/format';
  import { libraryById, session } from '../lib/session.svelte';

  let { entry, onclose, preview = true, empty = 'Select a photo to see its facts.' }: { entry: Entry | null; onclose?: () => void; preview?: boolean; empty?: string } = $props();

  let copies = $state<Entry[] | null>(null);
  let copiesFor = '';

  $effect(() => {
    const e = entry;
    copies = null;
    if (!e?.sha256) return;
    const key = e.id + e.sha256;
    copiesFor = key;
    const libs = session.libraries.filter((l) => !l.offline);
    api
      .batch(libs.map((l) => ({ method: 'GET', path: `/v1/entries?library=${encodeURIComponent(l.id)}&sha256=${e.sha256}` })))
      .then((r) => {
        if (copiesFor !== key) return;
        const all: Entry[] = [];
        for (const x of r.responses || []) if (x.status === 200 && x.body?.items) all.push(...x.body.items);
        copies = all.filter((c) => c.id !== e.id && !c.trashed);
      })
      .catch(() => (copies = []));
  });

  const lib = $derived(entry ? libraryById(entry.library) : null);
  const folderPath = $derived(entry ? entry.path.split('/').slice(0, -1).join(' / ') || '/' : '');
  const pv = $derived(entry ? previewUrl(entry, 640) : null);
</script>

<aside class="info" aria-label="Info">
  <div class="mod-h">
    <span class="ttl">Info</span>
    {#if onclose}<button class="hbtn" type="button" aria-label="Close the info panel (I)" onclick={onclose}><Icon name="x" size={14} /></button>{/if}
  </div>
  {#if !entry}
    <p class="hint" style="padding: 0 calc(var(--gutter) + var(--inset))">{empty}</p>
  {:else}
    {#if preview && pv}
      <div class="ipv" style:background-color={entry.media?.color}><img src={pv} alt="" /></div>
    {/if}
    <section class="sec">
      <div class="sec-h"><span class="ttl ell" style="text-transform: none; letter-spacing: 0; font-size: 12px; font-weight: 600; color: var(--text-1)">{entry.name}</span>{#if entry.kind === 'raw'}<span class="pill acc">RAW</span>{/if}</div>
      <div class="kv">
        {#if entry.media?.taken}<span class="k">Taken</span><span class="v">{fullDate(entry.media.taken)}</span>{/if}
        <span class="k">Size</span><span class="v num">{#if entry.media?.width}{entry.media.width} × {entry.media.height} · {/if}{bytes(entry.size)}</span>
        <span class="k">Kind</span><span class="v">{kindLabel[entry.kind] || entry.kind}{entry.mime ? ' · ' + entry.mime : ''}</span>
        {#if entry.media?.duration}<span class="k">Duration</span><span class="v num">{Math.round(entry.media.duration)} s</span>{/if}
        <span class="k">Library</span><span class="v">{lib?.name || entry.library}</span>
        <span class="k">Folder</span><span class="v"><a class="acc" href="/folders/{entry.parent}">{folderPath}</a></span>
        <span class="k">Modified</span><span class="v">{fullDate(entry.modified)}</span>
        {#if entry.sha256}<span class="k">SHA-256</span><span class="v mono t2" title={entry.sha256}>{entry.sha256.slice(0, 8)}…{entry.sha256.slice(-4)}</span>{/if}
      </div>
    </section>
    <section class="sec">
      <div class="sec-h"><span class="ttl">Copies</span></div>
      <div class="kv">
        {#if !entry.sha256}
          <span class="k">—</span><span class="v t2">Not hashed yet.</span>
        {:else if copies === null}
          <span class="k">—</span><span class="v t2">Looking…</span>
        {:else if copies.length === 0}
          <span class="k">None</span><span class="v t2">The only file with these bytes.</span>
        {:else}
          {#each copies as c (c.id)}
            <span class="k">Same bytes</span><span class="v"><a class="t2" href="/folders/{c.parent}" title={c.path}>{libraryById(c.library)?.name || c.library}{c.path}</a></span>
          {/each}
        {/if}
      </div>
    </section>
    {#if entry.urls?.content}
      <div style="padding: 4px calc(var(--gutter)) 0; display: flex; gap: 8px">
        <a class="btn sm" href={entry.urls.content} download={entry.name} data-external><Icon name="download" size={14} />Download</a>
      </div>
    {/if}
  {/if}
</aside>

<style>
  .ipv {
    margin: 0 16px 12px;
    border-radius: 6px;
    overflow: hidden;
    background: var(--bg-tertiary);
    max-height: 240px;
    display: flex;
    justify-content: center;
  }
  .ipv img {
    max-width: 100%;
    max-height: 240px;
    object-fit: contain;
    display: block;
  }
</style>

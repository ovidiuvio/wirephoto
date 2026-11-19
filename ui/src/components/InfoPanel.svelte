<script lang="ts">
  // The info panel (1.4): an entry's facts. Copies elsewhere (same SHA-256) are looked up across the libraries this
  // person reads. Ratings, flags, labels and albums come with annotations (phase 4).
  import Icon from './Icon.svelte';
  import Stars from './Stars.svelte';
  import { api, previewUrl, type Collection, type Entry } from '../lib/api';
  import { bytes, fullDate, kindLabel } from '../lib/format';
  import { feature, libraryById, session } from '../lib/session.svelte';
  import { annotate, LABELS, labelName } from '../lib/organise.svelte';
  import { ui } from '../lib/ui.svelte';

  let {
    entry,
    onclose,
    preview = true,
    empty = 'Select a photo to see its facts.',
    album = null,
    oncaption,
  }: { entry: Entry | null; onclose?: () => void; preview?: boolean; empty?: string; album?: Collection | null; oncaption?: (e: Entry) => void } = $props();

  // Its annotations, read when the listing did not carry them.
  $effect(() => {
    const e = entry;
    if (!e || e.annotations || !feature('annotations') || e.kind === 'folder') return;
    api.entry(e.id, 'annotations,albums').then((x) => {
      if (entry?.id === e.id) {
        e.annotations = x.annotations;
        e.albums = x.albums;
      }
    }, () => {});
  });

  // The albums that hold it.
  let holders = $state<Collection[] | null>(null);
  $effect(() => {
    const e = entry;
    holders = null;
    if (!e || !feature('collections') || e.kind === 'folder') return;
    void e.albums;
    api.entryCollections(e.id).then((r) => {
      if (entry?.id === e.id) holders = r.items;
    }, () => (holders = []));
  });
  const ann = $derived(entry?.annotations);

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
    {#if feature('annotations')}
      <section class="sec">
        <div class="sec-h"><span class="ttl">Rating, flag, label</span></div>
        <div class="rate">
          <Stars value={ann?.rating || 0} size={16} onset={(v) => annotate([entry!], { rating: v }, { quiet: true })} />
          <span class="grow"></span>
          <button class="ibtn" class:on={ann?.flag === 1} type="button" aria-label="Pick (P)" title="Pick (P)" aria-pressed={ann?.flag === 1} onclick={() => annotate([entry!], { flag: ann?.flag === 1 ? 0 : 1 }, { quiet: true })}><Icon name="flag" /></button>
          <button class="ibtn" class:rej={ann?.flag === -1} type="button" aria-label="Reject (X)" title="Reject (X)" aria-pressed={ann?.flag === -1} onclick={() => annotate([entry!], { flag: ann?.flag === -1 ? 0 : -1 }, { quiet: true })}><Icon name="xCircle" /></button>
          <button class="ibtn" class:fav={ann?.favourite} type="button" aria-label="Favourite (H)" title="Favourite (H)" aria-pressed={!!ann?.favourite} onclick={() => annotate([entry!], { favourite: !ann?.favourite }, { quiet: true })}><Icon name="heart" duo={ann?.favourite} fill={ann?.favourite} /></button>
        </div>
        <div class="labels" role="radiogroup" aria-label="Colour label">
          {#each LABELS as l (l.id)}
            <button class="lab" class:on={ann?.label === l.id} type="button" role="radio" aria-checked={ann?.label === l.id} aria-label="{l.name} label{l.key ? ' (' + l.key + ')' : ''}" title="{l.name}{l.key ? ' (' + l.key + ')' : ''}" style:background={l.color} onclick={() => annotate([entry!], { label: ann?.label === l.id ? null : l.id }, { quiet: true })}></button>
          {/each}
          <span class="t3" style="font-size: 11px; margin-left: 4px">{ann?.label ? labelName(ann.label) : ''}</span>
        </div>
        <div class="keys">0–5 rate · P pick · X reject · U unflag · 6–9 labels · H favourite. Everyone who sees the photo sees these but the heart; lith and lithmakase read the same values.</div>
      </section>
      <section class="sec">
        <div class="sec-h"><span class="ttl">Keywords</span><button class="act" type="button" aria-label="Edit keywords (K)" title="Keywords (K)" onclick={() => (ui.dialog = { kind: 'keywords', entries: [entry!] })}><Icon name="plus" size={12} /></button></div>
        <div class="kw">
          {#each ann?.keywords || [] as k (k.join('/'))}
            <a class="kwc" href="/search?q={encodeURIComponent('keyword:"' + k.join('/') + '"')}" title="Photos with {k.join(' › ')}">{k.join(' › ')}</a>
          {/each}
          {#if !ann?.keywords?.length}<span class="t3" style="font-size: 12px">None</span>{/if}
        </div>
      </section>
    {/if}
    {#if album?.kind === 'album' && entry.item}
      <section class="sec">
        <div class="sec-h"><span class="ttl">Caption in {album.name}</span>{#if oncaption}<button class="act" type="button" aria-label="Edit the caption" onclick={() => oncaption!(entry!)}><Icon name="tag" size={12} /></button>{/if}</div>
        <div class="kv"><span class="v wrap t2" style="grid-column: 1 / -1">{entry.item.caption || 'None'}</span></div>
      </section>
    {/if}
    {#if feature('collections')}
      <section class="sec">
        <div class="sec-h"><span class="ttl">{holders && holders.length ? 'In ' + holders.length + (holders.length === 1 ? ' album' : ' albums') : 'Albums'}</span><button class="act" type="button" aria-label="Add to an album (A)" title="Add to albums (A)" onclick={() => (ui.dialog = { kind: 'albums', entries: [entry!] })}><Icon name="plus" size={12} /></button></div>
        <div class="sec-b">
          {#if holders === null}
            <div class="row t3">…</div>
          {:else}
            {#each holders as c (c.id)}
              <a class="row" href="/albums/{c.id}"><Icon name={c.kind === 'smart' ? 'smart' : 'albums'} /><span class="ell">{c.name}</span><span class="cnt">{c.mine ? 'yours' : 'by ' + c.owner.name}</span></a>
            {/each}
            {#if !holders.length}<div class="row t3">In no album</div>{/if}
          {/if}
        </div>
      </section>
    {/if}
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
  .rate {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 8px 8px 4px;
  }
  .rate .on {
    color: var(--accent);
  }
  .rate .rej {
    color: var(--danger-text);
  }
  .rate .fav {
    color: #ff6b8a;
  }
  .labels {
    display: flex;
    gap: 8px;
    padding: 6px 12px 10px;
    align-items: center;
  }
  .lab {
    width: 22px;
    height: 22px;
    border-radius: 11px;
    border: 0;
    padding: 0;
    opacity: 0.45;
    box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.3);
  }
  .lab.on {
    opacity: 1;
    box-shadow: 0 0 0 2px #121214, 0 0 0 4px rgba(255, 255, 255, 0.7);
  }
  .lab:hover {
    opacity: 1;
  }
  .keys {
    font-size: 11px;
    color: var(--text-3);
    padding: 0 12px 8px;
    line-height: 1.45;
  }
  .kw {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    padding: 8px var(--inset) 10px;
  }
  .kwc {
    height: 22px;
    display: inline-flex;
    align-items: center;
    padding: 0 8px;
    border-radius: 11px;
    background: rgba(255, 255, 255, 0.06);
    font-size: 11.5px;
    color: var(--text-1);
  }
  .kwc:hover {
    background: rgba(var(--accent-rgb), 0.16);
    color: var(--accent-hover);
  }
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

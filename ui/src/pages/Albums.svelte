<script lang="ts">
  // Albums (1.5, 1.6): the person's albums, smart albums and sets as cards (cover, count, shared badge); a set opens
  // as a group with breadcrumbs. /albums/<id> is one album (AlbumView).
  import Icon from '../components/Icon.svelte';
  import Modal from '../components/Modal.svelte';
  import AlbumView from './AlbumView.svelte';
  import { api, type Collection } from '../lib/api';
  import { n, plural, shortDate } from '../lib/format';
  import { navigate, router, setQuery } from '../lib/router.svelte';
  import { fail, toast } from '../lib/toast.svelte';
  import { ui } from '../lib/ui.svelte';
  import { feature } from '../lib/session.svelte';
  import ShareDialog from '../components/ShareDialog.svelte';
  import { onCollection } from '../lib/changes.svelte';

  const id = $derived(router.page.parts[1] || null);
  const setId = $derived(router.page.query.get('set'));
  const sort = $derived(router.page.query.get('sort') || 'recent');

  let all = $state<Collection[] | null>(null);
  let sharing = $state<Collection | null>(null);
  let error = $state<string | null>(null);

  async function load() {
    try {
      all = (await api.collections()).items;
      error = null;
    } catch (e) {
      error = (e as Error).message;
      all = [];
    }
  }
  $effect(() => {
    if (!id) void load();
  });
  // Albums changed elsewhere (another tab, a member, lithmakase): the cards follow.
  $effect(() =>
    onCollection((c) => {
      if (!all) return;
      if (c.trashed) all = all.filter((x) => x.id !== c.id);
      else if (all.some((x) => x.id === c.id)) all = all.map((x) => (x.id === c.id ? c : x));
      else all = [...all, c];
    }),
  );

  const set = $derived(setId && all ? all.find((c) => c.id === setId) || null : null);
  const shown = $derived.by(() => {
    const list = (all || []).filter((c) => (setId ? c.parent === setId : !c.parent || !(all || []).some((p) => p.id === c.parent)));
    const by: Record<string, (a: Collection, b: Collection) => number> = {
      recent: (a, b) => (a.updated < b.updated ? 1 : -1),
      name: (a, b) => a.name.localeCompare(b.name),
      created: (a, b) => (a.created < b.created ? 1 : -1),
    };
    return [...list].sort((a, b) => (a.kind === 'set') !== (b.kind === 'set') ? (a.kind === 'set' ? -1 : 1) : (by[sort] || by.recent)(a, b));
  });
  const chain = $derived.by(() => {
    const out: Collection[] = [];
    let cur = set;
    for (let g = 0; cur && g < 16; g++) {
      out.unshift(cur);
      cur = cur.parent ? (all || []).find((c) => c.id === cur!.parent) || null : null;
    }
    return out;
  });

  $effect(() => {
    if (!id) ui.scope = { name: set ? 'Albums › ' + set.name : 'Albums', count: all ? plural(shown.filter((c) => c.kind !== 'set').length, 'album') : '' };
  });

  // ---- making ----
  let make = $state<null | { kind: 'album' | 'smart' | 'set'; name: string; rules: string; busy: boolean; error: string; count: string }>(null);
  let countTimer = 0;
  let countSeq = 0;
  function liveCount() {
    clearTimeout(countTimer);
    if (!make || make.kind !== 'smart') return;
    const rules = make.rules.trim();
    if (!rules) {
      make.count = '';
      return;
    }
    const my = ++countSeq;
    countTimer = window.setTimeout(async () => {
      try {
        const r = await api.search({ q: rules, limit: 200 });
        if (my === countSeq && make) make.count = (r.next ? n(r.items.length) + '+' : n(r.items.length)) + (r.items.length === 1 ? ' photo matches' : ' photos match') + (r.partial ? ' so far' : '');
      } catch (e) {
        if (my === countSeq && make) make.count = (e as Error).message;
      }
    }, 350);
  }

  async function create(e: Event) {
    e.preventDefault();
    if (!make) return;
    make.busy = true;
    make.error = '';
    try {
      const c = await api.createCollection({ kind: make.kind, name: make.name.trim(), ...(setId ? { parent: setId } : {}), ...(make.kind === 'smart' ? { rules: make.rules.trim() } : {}) });
      make = null;
      if (c.kind === 'set') {
        await load();
        toast({ title: 'Made the set “' + c.name + '”', message: 'Drag albums into it, or make them from inside it.' });
      } else navigate('/albums/' + c.id);
    } catch (err) {
      if (make) {
        make.busy = false;
        make.error = (err as Error).message;
      }
    }
  }

  async function trashSet(c: Collection) {
    try {
      await api.trashCollection(c.id);
      await load();
      toast({
        title: 'Moved “' + c.name + '” to the album trash',
        message: 'Its photos are untouched.',
        action: { label: 'Undo', run: async () => { await api.updateCollection(c.id, { trashed: false }).catch((e) => fail('Could not undo', e)); await load(); } },
      });
    } catch (e) {
      fail('Could not delete the set', e);
    }
  }

  const coverUrl = (c: Collection, size = 640) => c.cover?.preview?.replace('{size}', String(size)) || null;
</script>

{#if id}
  {#key id}<AlbumView {id} />{/key}
{:else}
  <div class="scroll">
    <div class="page" style="max-width: none">
      <div style="display: flex; align-items: flex-start; gap: 12px; flex-wrap: wrap">
        <div class="grow">
          {#if set}
            <div class="crumbs" style="margin-bottom: 4px; font-size: 12px">
              <a class="t2" href="/albums">Albums</a>
              {#each chain as c (c.id)}<span class="sepdot">›</span><a class:t2={c.id !== set.id} href="/albums?set={c.id}">{c.name}</a>{/each}
            </div>
          {/if}
          <h1 class="h1">{set ? set.name : 'Albums'}</h1>
          <p class="lead" style="margin: 0">{set ? 'A set of albums.' : 'Albums hold references to photos, never copies: a photo can be in any number of them, and deleting an album leaves its photos where they are.'}</p>
        </div>
        <div class="seg" role="group" aria-label="Sort">
          <button class:on={sort === 'recent'} type="button" onclick={() => setQuery({ sort: null })}>Recent</button>
          <button class:on={sort === 'name'} type="button" onclick={() => setQuery({ sort: 'name' })}>Name</button>
          <button class:on={sort === 'created'} type="button" onclick={() => setQuery({ sort: 'created' })}>Made</button>
        </div>
        <button class="btn" type="button" onclick={() => (make = { kind: 'set', name: '', rules: '', busy: false, error: '', count: '' })}><Icon name="folder" size={14} />New set</button>
        <button class="btn" type="button" onclick={() => (make = { kind: 'smart', name: '', rules: '', busy: false, error: '', count: '' })}><Icon name="smart" size={14} />New smart album</button>
        <button class="btn pri" type="button" onclick={() => (make = { kind: 'album', name: '', rules: '', busy: false, error: '', count: '' })}><Icon name="plus" size={14} />New album</button>
      </div>
      {#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
      {#if all === null}
        <div class="empty"><span class="spinner"></span></div>
      {:else if !shown.length}
        <div class="empty">
          <div>{set ? 'This set is empty.' : 'No albums yet.'}</div>
          <button class="start" type="button" onclick={() => (make = { kind: 'album', name: '', rules: '', busy: false, error: '', count: '' })}><Icon name="albums" /><div><b>Make an album</b><span>Or select photos anywhere and press A.</span></div></button>
        </div>
      {:else}
        <div class="acards">
          {#each shown as c (c.id)}
            {#if c.kind === 'set'}
              <div class="acard">
                <a class="set" href="/albums?set={c.id}" aria-label="Set {c.name}"><Icon name="folder" size={20} duo /><span class="num">{plural((all || []).filter((x) => x.parent === c.id).length, 'album')}</span></a>
                <div class="nm"><a class="ell" href="/albums?set={c.id}">{c.name}</a>{#if c.access === 'edit' && feature('shares')}<button class="ibtn small" type="button" aria-label="Share the set {c.name}" title="Share the set" onclick={() => (sharing = c)}><Icon name="share" size={12} /></button>{/if}{#if c.access === 'edit'}<button class="ibtn small" type="button" aria-label="Delete the set {c.name}" title="Delete the set (its albums stay)" onclick={() => trashSet(c)}><Icon name="trash" size={12} /></button>{/if}</div>
                <div class="mt">Set{!c.mine ? ' · ' + c.owner.name + '’s' : ''}</div>
              </div>
            {:else}
              <a class="acard" href="/albums/{c.id}">
                <div class="mos" style:background-color={c.cover?.color || undefined}>
                  {#if coverUrl(c)}<img src={coverUrl(c)} alt="" loading="lazy" />{:else}<span class="noc"><Icon name={c.kind === 'smart' ? 'smart' : 'albums'} size={20} /></span>{/if}
                </div>
                <div class="nm"><span class="ell">{c.name}</span>{#if c.kind === 'smart'}<span class="pill acc">SMART</span>{/if}{#if c.shared}<span class="shr" title="Shared"><Icon name="link" size={12} /></span>{/if}</div>
                <div class="mt num">{plural(c.count, 'photo')} · {shortDate(new Date(c.updated))}{!c.mine ? ' · ' + c.owner.name + '’s' : ''}</div>
              </a>
            {/if}
          {/each}
        </div>
      {/if}
      <p class="hint"><a class="acc" href="/trash#albums">Album trash</a>: deleted albums stay there for 30 days.</p>
    </div>
  </div>
{/if}

{#if sharing}
  <ShareDialog target={sharing.id} kind={sharing.kind} name={sharing.name} onclose={() => (sharing = null)} />
{/if}

{#if make}
  <Modal title={make.kind === 'album' ? 'New album' + (set ? ' in ' + set.name : '') : make.kind === 'smart' ? 'New smart album' : 'New set'} onclose={() => (make = null)}>
    <form style="display: contents" onsubmit={create}>
      <div class="field"><label for="mk-name">Name</label><input id="mk-name" class="inp" type="text" bind:value={make.name} required maxlength="200" /></div>
      {#if make.kind === 'smart'}
        <div class="field">
          <label for="mk-rules">Rules</label>
          <input id="mk-rules" class="inp mono" type="text" bind:value={make.rules} oninput={liveCount} placeholder={'rating:>=4 taken:2026 -flag:reject'} spellcheck="false" autocomplete="off" />
        </div>
        <p class="hint" style="margin: 0; font-size: 11.5px">{make.count || 'The search language: kind:raw, taken:2026-10, rating:>=4, flag:pick, label:green, keyword:Travel/Portugal, fav:yes, in:"Album", under:<folder>, lib:Photos, dup:yes, noalbum:yes; - before a term excludes it. Each person sees only what they may read.'}</p>
      {:else if make.kind === 'album'}
        <p class="hint" style="margin: 0">Fill it from any grid: select photos and press A. Or upload straight into it.</p>
      {:else}
        <p class="hint" style="margin: 0">A set groups albums, like a folder of albums.</p>
      {/if}
      {#if make.error}<div class="note err"><Icon name="alert" /><span>{make.error}</span></div>{/if}
      <div class="mfoot"><button class="btn" type="button" onclick={() => (make = null)}>Cancel</button><button class="btn pri" type="submit" disabled={make.busy || !make.name.trim() || (make.kind === 'smart' && !make.rules.trim())}>Make {make.kind === 'set' ? 'set' : 'album'}</button></div>
    </form>
  </Modal>
{/if}

<style>
  .acards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 20px;
  }
  .acard {
    display: flex;
    flex-direction: column;
    gap: 6px;
    border-radius: 8px;
    min-width: 0;
  }
  .mos,
  .set {
    aspect-ratio: 4 / 3;
    border-radius: 6px;
    overflow: hidden;
    background: var(--bg-tertiary);
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.05);
    transition: transform var(--medium), box-shadow var(--medium);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .mos img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .noc {
    color: var(--text-3);
  }
  .set {
    background: var(--band);
    border: 1px dashed rgba(255, 255, 255, 0.14);
    box-shadow: none;
    color: var(--text-2);
    flex-direction: column;
    gap: 6px;
    font-size: 11px;
  }
  .acard:hover .mos,
  .acard:hover .set {
    transform: translateY(-2px);
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.3);
  }
  .nm {
    font-size: 13px;
    font-weight: 600;
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .mt {
    font-size: 11px;
    color: var(--text-3);
  }
  .shr {
    color: var(--accent);
    display: flex;
  }
  .small {
    width: 22px;
    height: 22px;
    margin-left: auto;
    opacity: 0;
  }
  .acard:hover .small {
    opacity: 1;
  }
</style>

<script lang="ts">
  // Duplicates (1.10): files with the same bytes across the libraries this person reads, and how much the copies
  // take. "Keep this one" trashes the others and moves their album places, keywords, favourites and any rating the
  // kept one lacks to it, so nothing said about them is lost.
  import Icon from '../components/Icon.svelte';
  import { api, previewUrl, type DupGroup, type Entry } from '../lib/api';
  import { bytes, fullDate, n, plural } from '../lib/format';
  import { libraryById, session } from '../lib/session.svelte';
  import { restore } from '../lib/actions';
  import { fail, toast } from '../lib/toast.svelte';
  import { router, setQuery } from '../lib/router.svelte';
  import { ui } from '../lib/ui.svelte';
  import { untrack } from 'svelte';

  const lib = $derived(router.page.query.get('library') || '');
  let groups = $state<DupGroup[] | null>(null);
  let total = $state<{ groups: number; wasted: number } | null>(null);
  let next = $state<string | null | undefined>(undefined);
  let error = $state<string | null>(null);
  let busy = $state(false);
  let seq = 0;

  async function load(reset: boolean) {
    const my = reset ? ++seq : seq;
    busy = true;
    try {
      const r = await api.duplicates({ library: lib || undefined, cursor: reset ? undefined : next || undefined, limit: 50 });
      if (my !== seq) return;
      groups = reset ? r.groups : [...(groups || []), ...r.groups];
      next = r.next;
      total = r.total;
      error = null;
    } catch (e) {
      if (my === seq) {
        error = (e as Error).message;
        groups = groups || [];
      }
    } finally {
      if (my === seq) busy = false;
    }
  }

  $effect(() => {
    void lib;
    untrack(() => {
      groups = null;
      void load(true);
    });
  });

  $effect(() => {
    ui.scope = { name: 'Duplicates', count: total ? plural(total.groups, 'group') + ' · ' + bytes(total.wasted) + ' in copies' : '' };
  });

  let keeping = $state<string | null>(null);
  async function keep(g: DupGroup, k: Entry) {
    const others = g.items.filter((e) => e.id !== k.id);
    keeping = g.sha256;
    try {
      const r = await api.keepDuplicate(k.id, others.map((e) => e.id));
      groups = (groups || []).filter((x) => x.sha256 !== g.sha256);
      if (total) total = { groups: total.groups - 1, wasted: Math.max(0, total.wasted - g.wasted) };
      toast({
        title: 'Kept ' + k.name + ', ' + plural(r.trashed, 'copy', 'copies') + ' to the trash',
        message: 'Their albums, keywords and favourites moved to the one kept.',
        action: { label: 'Undo', run: async () => { await restore(others, true); void load(true); } },
      });
    } catch (e) {
      fail('Could not tidy these copies', e);
    } finally {
      keeping = null;
    }
  }

  const where = (e: Entry) => (libraryById(e.library)?.name || e.library) + ' / ' + (e.path.split('/').slice(1, -1).join(' / ') || '');
  const writable = (e: Entry) => {
    const l = libraryById(e.library);
    return !!l && !l.readOnly && l.access !== 'read';
  };
</script>

<div class="scroll">
  <div class="page" style="max-width: 1400px">
    <div style="display: flex; gap: 12px; align-items: flex-start; flex-wrap: wrap">
      <div class="grow">
        <h1 class="h1">Duplicates</h1>
        <p class="lead" style="margin: 0">Files with exactly the same bytes, in the libraries you read. Keeping one moves the others to the trash, and what was said about them (albums, keywords, favourites, a rating the kept one lacks) to the one kept. Near-duplicates, like bursts and edited exports, are not looked for.</p>
      </div>
      <select class="sel-f tall" aria-label="Library" value={lib} onchange={(e) => setQuery({ library: (e.currentTarget as HTMLSelectElement).value || null })}>
        <option value="">Across all libraries</option>
        {#each session.libraries.filter((l) => !l.virtual) as l (l.id)}<option value={l.id}>Within {l.name}</option>{/each}
      </select>
    </div>
    {#if total}
      <div class="tiles">
        <div class="stat"><span class="slabel">Groups</span><span class="v">{n(total.groups)}</span><span class="s">sets of the same bytes</span></div>
        <div class="stat"><span class="slabel">In copies</span><span class="v">{bytes(total.wasted)}</span><span class="s">freed by keeping one of each</span></div>
      </div>
    {/if}
    {#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
    {#if groups === null}
      <div class="empty"><span class="spinner"></span></div>
    {:else if !groups.length}
      <div class="empty"><Icon name="checkCircle" size={20} /><div>No duplicates{lib ? ' in ' + (libraryById(lib)?.name || lib) : ''}. Files are compared once they are hashed: Overview shows how far that is.</div></div>
    {:else}
      {#each groups as g (g.sha256)}
        <section class="box">
          <h2><Icon name="dup" size={14} />{plural(g.count, 'copy', 'copies')} of {bytes(g.size)}<span class="t3" style="font-weight: 600; letter-spacing: 0; text-transform: none">· {bytes(g.wasted)} in copies · <span class="mono">{g.sha256.slice(0, 12)}…</span></span></h2>
          <div class="dups">
            {#each g.items as e (e.id)}
              <div class="dup">
                <div class="thumb" style:background-color={e.media?.color || 'var(--bg-tertiary)'}>{#if previewUrl(e, 320)}<img src={previewUrl(e, 320)} alt="" loading="lazy" />{/if}</div>
                <b class="ell" title={e.name}>{e.name}</b>
                <a class="t2 ell" href="/folders/{e.parent}" title={e.path}>{where(e)}</a>
                <span class="t3">{e.media?.taken ? 'Taken ' + fullDate(e.media.taken) : 'Changed ' + fullDate(e.modified)}</span>
                <span class="t3">{e.albums ? 'In ' + plural(e.albums, 'album') : 'In no album'}{e.annotations?.rating ? ' · ' + '★'.repeat(e.annotations.rating) : ''}{e.annotations?.favourite ? ' · ♥' : ''}{e.annotations?.keywords?.length ? ' · ' + plural(e.annotations.keywords.length, 'keyword') : ''}</span>
                <button class="btn sm" type="button" disabled={keeping === g.sha256 || !g.items.filter((x) => x.id !== e.id).every(writable)} title={g.items.filter((x) => x.id !== e.id).every(writable) ? 'Keep this one; the others go to the trash' : 'Some of the others are in a library you may not change'} onclick={() => keep(g, e)}><Icon name="check" size={14} />Keep this one</button>
              </div>
            {/each}
          </div>
        </section>
      {/each}
      {#if next}<button class="btn" type="button" disabled={busy} onclick={() => load(false)}>{busy ? 'Reading…' : 'More groups'}</button>{/if}
    {/if}
  </div>
</div>

<style>
  .tiles {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 220px));
    gap: 12px;
  }
  .dups {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 14px;
  }
  .dup {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12px;
    min-width: 0;
  }
  .dup .btn {
    margin-top: 6px;
    align-self: flex-start;
  }
  .thumb {
    aspect-ratio: 3 / 2;
    border-radius: 6px;
    overflow: hidden;
    margin-bottom: 4px;
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
</style>

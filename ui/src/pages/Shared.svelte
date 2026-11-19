<script lang="ts">
  // Sharing (1.7): what others share with this person (albums and sets, with their role and who shared them), and
  // what they share themselves (people and links, views and downloads), revoked in one click.
  import Icon from '../components/Icon.svelte';
  import ShareDialog from '../components/ShareDialog.svelte';
  import { api, type Collection, type Share, type ShareRole } from '../lib/api';
  import { n, plural, shortDate } from '../lib/format';
  import { router, setQuery } from '../lib/router.svelte';
  import { fail, toast } from '../lib/toast.svelte';
  import { ui } from '../lib/ui.svelte';

  const tab = $derived(router.page.query.get('tab') === 'mine' ? 'mine' : 'with');

  let withMe = $state<(Collection & { role: ShareRole; sharedBy: { id: string; name?: string } })[] | null>(null);
  let mine = $state<Share[] | null>(null);
  let cols = $state<Collection[]>([]);
  let error = $state('');

  async function load() {
    try {
      const [a, b, c] = await Promise.all([api.sharedWithMe(), api.shares(), api.collections()]);
      withMe = a.items;
      mine = b.items;
      cols = c.items;
    } catch (e) {
      error = (e as Error).message;
      withMe = withMe || [];
      mine = mine || [];
    }
  }
  void load();

  $effect(() => {
    ui.scope = { name: 'Shared', count: tab === 'with' && withMe ? plural(withMe.length, 'album') : mine ? plural(mine.length, 'share') : '' };
  });

  // What a share is of: an album or set by its card, a folder by its entry.
  let names = $state<Record<string, { name: string; kind: 'album' | 'smart' | 'set' | 'folder'; href: string }>>({});
  $effect(() => {
    for (const s of mine || []) {
      if (names[s.target]) continue;
      const c = cols.find((x) => x.id === s.target);
      if (c) names[s.target] = { name: c.name, kind: c.kind, href: c.kind === 'set' ? '/albums?set=' + c.id : '/albums/' + c.id };
      else if (s.target.startsWith('ent_')) {
        names[s.target] = { name: '…', kind: 'folder', href: '/folders/' + s.target };
        api.entry(s.target).then((e) => (names[s.target] = { name: e.name || e.path, kind: 'folder', href: '/folders/' + e.id }), () => {});
      }
    }
  });

  let open = $state<Share | null>(null);
  async function revoke(s: Share) {
    try {
      await api.revokeShare(s.id);
      mine = (mine || []).filter((x) => x.id !== s.id);
      toast({ title: 'Stopped sharing ' + (names[s.target]?.name || ''), message: s.link ? 'The link now answers “not found”.' : 'It left their Shared with me.' });
    } catch (e) {
      fail('Could not stop sharing', e);
    }
  }

  const ROLE: Record<string, string> = { viewer: 'You can see it', contributor: 'You can add photos', editor: 'You can edit it' };
  const cover = (c: Collection) => c.cover?.preview?.replace('{size}', '640') || null;
</script>

<div class="scroll">
  <div class="page" style="max-width: none">
    <div style="display: flex; gap: 12px; align-items: flex-start; flex-wrap: wrap">
      <div class="grow">
        <h1 class="h1">Shared</h1>
        <p class="lead" style="margin: 0">Albums others share with you, and what you share: with people here, or by a link.</p>
      </div>
      <div class="seg" role="tablist">
        <button class:on={tab === 'with'} type="button" role="tab" aria-selected={tab === 'with'} onclick={() => setQuery({ tab: null })}>Shared with me</button>
        <button class:on={tab === 'mine'} type="button" role="tab" aria-selected={tab === 'mine'} onclick={() => setQuery({ tab: 'mine' })}>Shared by me</button>
      </div>
    </div>
    {#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
    {#if tab === 'with'}
      {#if withMe === null}
        <div class="empty"><span class="spinner"></span></div>
      {:else if !withMe.length}
        <div class="empty"><Icon name="people" size={20} /><div>Nobody shares an album with you yet.</div></div>
      {:else}
        <div class="acards">
          {#each withMe as c (c.id)}
            <a class="acard" href={c.kind === 'set' ? '/albums?set=' + c.id : '/albums/' + c.id}>
              <div class="mos" style:background-color={c.cover?.color || undefined}>{#if cover(c)}<img src={cover(c)} alt="" loading="lazy" />{:else}<Icon name={c.kind === 'set' ? 'folder' : 'albums'} size={20} />{/if}</div>
              <div class="nm"><span class="ell">{c.name}</span></div>
              <div class="mt">{c.kind === 'set' ? 'Set' : plural(c.count, 'photo')} · from {c.sharedBy.name || c.owner.name} · {ROLE[c.role] || c.role}</div>
            </a>
          {/each}
        </div>
      {/if}
    {:else if mine === null}
      <div class="empty"><span class="spinner"></span></div>
    {:else if !mine.length}
      <div class="empty"><Icon name="share" size={20} /><div>You share nothing yet. Share an album from its page, or a folder from Folders.</div></div>
    {:else}
      <div class="card tbl-box">
        <table class="tbl">
          <thead><tr><th>What</th><th>With</th><th class="hide-s">Link</th><th class="r hide-s">Views</th><th class="r hide-s">Downloads</th><th></th></tr></thead>
          <tbody>
            {#each mine as s (s.id)}
              {@const t = names[s.target]}
              <tr>
                <td><a href={t?.href || '#'}><Icon name={t?.kind === 'folder' ? 'folder' : t?.kind === 'set' ? 'folder' : 'albums'} size={14} /> {t?.name || s.target}</a></td>
                <td class="t2">{s.members.length ? s.members.map((m) => (m.display || m.name || m.user) + ' (' + m.role + ')').join(', ') : '—'}</td>
                <td class="t2 hide-s">{s.link ? (s.link.expires ? 'until ' + shortDate(new Date(s.link.expires)) : 'no expiry') + (s.link.password ? ' · password' : '') : '—'}</td>
                <td class="r hide-s">{n(s.usage.views)}</td>
                <td class="r hide-s">{n(s.usage.downloads)}</td>
                <td class="acts">
                  {#if t}<button class="btn sm ghost" type="button" onclick={() => (open = s)}>Change</button>{/if}
                  <button class="btn sm ghost danger" type="button" onclick={() => revoke(s)}>Stop</button>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </div>
</div>

{#if open && names[open.target]}
  <ShareDialog target={open.target} kind={names[open.target].kind} name={names[open.target].name} onclose={() => { open = null; void load(); }} />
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
    min-width: 0;
  }
  .mos {
    aspect-ratio: 4 / 3;
    border-radius: 6px;
    overflow: hidden;
    background: var(--bg-tertiary);
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-3);
    transition: transform var(--medium);
  }
  .acard:hover .mos {
    transform: translateY(-2px);
  }
  .mos img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .nm {
    font-size: 13px;
    font-weight: 600;
    display: flex;
    min-width: 0;
  }
  .mt {
    font-size: 11px;
    color: var(--text-3);
  }
</style>

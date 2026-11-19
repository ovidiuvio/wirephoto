<script lang="ts">
  // Settings › Backups (1.12): copies of state.db (accounts, keys, albums, ratings, shares, settings), made on a
  // schedule and here on demand, the newest kept. The photos themselves are never in them: they stay on their disks.
  import Icon from '../../components/Icon.svelte';
  import { api } from '../../lib/api';
  import { ago, bytes, fullDate } from '../../lib/format';
  import { fail, toast } from '../../lib/toast.svelte';
  import { isOwner } from '../../lib/session.svelte';

  let items = $state<{ name: string; size: number; created: string }[] | null>(null);
  let keep = $state<number | null>(null);
  let error = $state('');
  let busy = $state(false);

  async function load() {
    try {
      const r = await api.backups();
      items = [...r.items].sort((a, b) => (a.created < b.created ? 1 : -1));
      keep = r.keep ?? null;
    } catch (e) {
      error = (e as Error).message;
      items = [];
    }
  }
  void load();

  async function make() {
    busy = true;
    try {
      const b = await api.makeBackup();
      await load();
      toast({ title: 'Backed up', message: b.name + (b.size ? ' · ' + bytes(b.size) : '') });
    } catch (e) {
      fail('Could not make a backup', e);
    } finally {
      busy = false;
    }
  }
</script>

<div style="display: flex; align-items: flex-start; gap: 12px">
  <div class="grow">
    <h1 class="h1">Backups</h1>
    <p class="lead">Made every night, and here when you ask. Copies of wirephoto’s own state: accounts, keys, albums, ratings and keywords, shares and settings{keep ? ', the newest ' + keep + ' kept' : ''}. Your photos are not in them: they stay where they are. The index and previews are rebuilt from the photos.</p>
  </div>
  <button class="btn pri" type="button" disabled={busy} onclick={make}><Icon name="download" size={14} />{busy ? 'Backing up…' : 'Back up now'}</button>
</div>
{#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
{#if items === null}
  <span class="spinner"></span>
{:else if !items.length}
  <p class="hint">No backups yet.</p>
{:else}
  <div class="card tbl-box">
    <table class="tbl">
      <thead><tr><th>Backup</th><th>Made</th><th class="r">Size</th><th></th></tr></thead>
      <tbody>
        {#each items as b (b.name)}
          <tr>
            <td class="mono">{b.name}</td>
            <td class="t2" title={fullDate(b.created)}>{ago(Date.parse(b.created) / 1000)}</td>
            <td class="r">{bytes(b.size)}</td>
            <td class="r">{#if isOwner()}<a class="btn sm ghost" href="/v1/admin/backups/{encodeURIComponent(b.name)}" download={b.name} data-external><Icon name="download" size={14} />Download</a>{:else}<span class="t3" style="font-size: 11px" title="A backup holds every account and key: only the owner downloads them">Owner only</span>{/if}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
  <p class="hint" style="margin-top: 12px">To restore one, stop wirephoto, put it in place of <span class="mono">state.db</span> in the data folder, and start it again.</p>
{/if}

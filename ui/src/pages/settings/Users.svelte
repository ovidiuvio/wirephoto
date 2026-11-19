<script lang="ts">
  // Settings › Users (1.12.3), read-only for now: who has an account and their role. Inviting and quotas come with
  // the users API.
  import Icon from '../../components/Icon.svelte';
  import Avatar from '../../components/Avatar.svelte';
  import { api, type AdminUser } from '../../lib/api';
  import { ago } from '../../lib/format';

  let users = $state<AdminUser[] | null>(null);
  let error = $state<string | null>(null);
  $effect(() => {
    api.users().then((r) => (users = r.items), (e) => (error = (e as Error).message));
  });
</script>

<h1 class="h1">Users</h1>
<p class="lead">The people with an account here. Each sees the libraries shared with everyone or with them, and their own; making accounts and changing roles comes next.</p>
{#if error}
  <div class="note err"><Icon name="alert" /><span>{error}</span></div>
{:else if !users}
  <span class="spinner"></span>
{:else}
  <div class="card tbl-box">
    <table class="tbl">
      <thead><tr><th>Person</th><th>Role</th><th class="hide-s">Personal library</th><th class="hide-s">Since</th><th></th></tr></thead>
      <tbody>
        {#each users as u (u.id)}
          <tr>
            <td><div style="display: flex; gap: 10px; align-items: center"><Avatar name={u.display} size={24} /><div><div>{u.display}</div><div class="t3 mono" style="font-size: 11px">{u.name}</div></div></div></td>
            <td>{u.role}</td>
            <td class="t2 hide-s">{u.personal || 'None yet'}</td>
            <td class="t2 hide-s">{ago(u.created)}</td>
            <td class="r">{#if u.disabled}<span class="pill err">DISABLED</span>{:else if u.invited}<span class="pill warn">INVITED</span>{/if}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}

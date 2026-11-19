<script lang="ts">
  // Settings (1.12): a section list beside one group at a time, lith's idiom. Members see Account, Libraries and their
  // own Keys; admin sections are hidden, not greyed.
  import Icon from '../components/Icon.svelte';
  import type { IconName } from '../lib/icons';
  import { navigate, router } from '../lib/router.svelte';
  import { isAdmin } from '../lib/session.svelte';
  import { ui } from '../lib/ui.svelte';
  import Account from './settings/Account.svelte';
  import Keys from './settings/Keys.svelte';
  import Libraries from './settings/Libraries.svelte';
  import Users from './settings/Users.svelte';

  const section = $derived(router.route.parts[1] || '');

  const groups = $derived<{ label: string; items: { id: string; label: string; icon: IconName; href?: string }[] }[]>([
    { label: '', items: [{ id: 'account', label: 'Account', icon: 'user' }] },
    {
      label: 'Server',
      items: [
        { id: 'libraries', label: 'Libraries', icon: 'server' },
        { id: 'keys', label: 'Keys', icon: 'key' },
        ...(isAdmin() ? [{ id: 'users', label: 'Users', icon: 'people' as IconName }] : []),
      ],
    },
    ...(isAdmin()
      ? [{ label: 'Engine', items: [
          { id: 'overview', label: 'Status', icon: 'pulse' as IconName, href: '/overview' },
          { id: 'activity', label: 'Logs and audit', icon: 'list' as IconName, href: '/activity' },
        ] }]
      : []),
  ]);

  $effect(() => {
    const known = ['account', 'libraries', 'keys', ...(isAdmin() ? ['users'] : [])];
    // Only while Settings is the page: a route leaving it must not be sent back here.
    if (router.route.parts[0] === 'settings' && !known.includes(section)) navigate('/settings/account', { replace: true });
  });

  $effect(() => {
    const all = groups.flatMap((g) => g.items);
    ui.scope = { name: 'Settings › ' + (all.find((i) => i.id === section)?.label || ''), count: '' };
  });
</script>

<div class="setwrap">
  <nav class="setnav" aria-label="Settings sections">
    {#each groups as g (g.label)}
      {#if g.label}<div class="grp">{g.label}</div>{/if}
      {#each g.items as i (i.id)}
        <a class="navi" class:on={section === i.id} href={i.href || '/settings/' + i.id} aria-current={section === i.id ? 'page' : undefined}><Icon name={i.icon} />{i.label}</a>
      {/each}
    {/each}
  </nav>
  <main class="setmain">
    <div class="inner">
      <div class="mnav">
        {#each groups.flatMap((g) => g.items).filter((i) => !i.href) as i (i.id)}
          <a class="chip" class:on={section === i.id} href="/settings/{i.id}">{i.label}</a>
        {/each}
      </div>
      {#if section === 'account'}
        <Account />
      {:else if section === 'keys'}
        <Keys />
      {:else if section === 'libraries'}
        <Libraries />
      {:else if section === 'users'}
        <Users />
      {/if}
    </div>
  </main>
</div>

<style>
  .mnav {
    display: none;
    gap: 6px;
    margin-bottom: 16px;
    overflow-x: auto;
  }
  @media (max-width: 767px) {
    .mnav {
      display: flex;
    }
  }
</style>

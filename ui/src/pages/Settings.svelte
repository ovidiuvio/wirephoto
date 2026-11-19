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
  import Server from './settings/Server.svelte';
  import Backups from './settings/Backups.svelte';
  import { SECTIONS } from '../lib/settings';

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
          { id: 'network', label: 'Network', icon: 'globe' as IconName },
          { id: 'people', label: 'People', icon: 'user' as IconName },
          { id: 'previews', label: 'Previews', icon: 'photos' as IconName },
          { id: 'decoding', label: 'Decoding', icon: 'cpu' as IconName },
          { id: 'background', label: 'Background work', icon: 'pulse' as IconName },
          { id: 'logs', label: 'Logs and audit', icon: 'list' as IconName },
          { id: 'server', label: 'Server', icon: 'server' as IconName },
          { id: 'backups', label: 'Backups', icon: 'download' as IconName },
          { id: 'activity', label: 'Activity', icon: 'activity' as IconName, href: '/activity' },
        ] }]
      : []),
  ]);

  $effect(() => {
    const known = ['account', 'libraries', 'keys', ...(isAdmin() ? ['users', 'backups', ...Object.keys(SECTIONS)] : [])];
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
      {:else if section === 'backups'}
        <Backups />
      {:else if SECTIONS[section]}
        {#key section}<Server {section} />{/key}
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

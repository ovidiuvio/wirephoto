<script lang="ts">
  // The rail (1.2): the screens; admin screens hidden, not greyed. Clicking the open tab closes its panel (lith).
  // Below 768 px it is the bottom tab bar.
  import Icon from './Icon.svelte';
  import type { IconName } from '../lib/icons';
  import { isAdmin } from '../lib/session.svelte';
  import { togglePanel, ui } from '../lib/ui.svelte';

  let { screen }: { screen: string } = $props();

  interface Tab {
    id: string;
    href: string;
    icon: IconName;
    label: string;
    panel?: boolean;
    dock?: boolean;
    mobile?: boolean;
  }

  const tabs = $derived<Tab[]>([
    { id: 'photos', href: '/photos', icon: 'photos', label: 'Photos', panel: true, mobile: true },
    { id: 'folders', href: '/folders', icon: 'folder', label: 'Folders', panel: true, mobile: true },
    { id: 'trash', href: '/trash', icon: 'trash', label: 'Trash', mobile: true },
  ]);
  const dock = $derived<Tab[]>([
    ...(isAdmin() ? [{ id: 'activity', href: '/activity', icon: 'activity' as IconName, label: 'Activity' }] : []),
    ...(isAdmin() ? [{ id: 'overview', href: '/overview', icon: 'pulse' as IconName, label: 'Server overview' }] : []),
    { id: 'settings', href: '/settings', icon: 'gear', label: 'Settings', mobile: true },
  ]);

  function click(e: MouseEvent, t: Tab) {
    if (t.panel && t.id === screen) {
      e.preventDefault();
      togglePanel();
    } else if (t.panel && !ui.panel) togglePanel(true);
  }
</script>

<nav class="rail" aria-label="Screens">
  {#each tabs as t, k (t.id)}
    {#if k === 2}<div class="sep dock-x"></div>{/if}
    <a class="tab" class:on={screen === t.id} class:dock-x={!t.mobile} href={t.href} aria-label={t.label} aria-current={screen === t.id ? 'page' : undefined} data-tip={t.label} onclick={(e) => click(e, t)}>
      <Icon name={t.icon} size={20} duo /><span class="tl">{t.label}</span>
    </a>
  {/each}
  {#each dock as t, k (t.id)}
    <a class="tab" class:dock={k === 0} class:dock-x={!t.mobile} href={t.href} class:on={screen === t.id} aria-label={t.label} aria-current={screen === t.id ? 'page' : undefined} data-tip={t.label} class:last={k === dock.length - 1}>
      <Icon name={t.icon} size={20} duo={t.icon !== 'pulse' && t.icon !== 'activity'} /><span class="tl">{t.label}</span>
    </a>
  {/each}
</nav>

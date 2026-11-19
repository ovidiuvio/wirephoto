<script lang="ts">
  import { onMount } from 'svelte';
  import { setUnauthorizedHandler } from './lib/api';
  import { navigate, router } from './lib/router.svelte';
  import { boot, session, sessionLost } from './lib/session.svelte';
  import Setup from './pages/Setup.svelte';
  import Login from './pages/Login.svelte';
  import Invite from './pages/Invite.svelte';
  import Shell from './components/Shell.svelte';
  import Toasts from './components/Toasts.svelte';
  import Icon from './components/Icon.svelte';

  setUnauthorizedHandler(sessionLost);
  onMount(() => {
    void boot();
  });

  // Where the person is sent: Setup while there is no owner, sign-in without a session, the app otherwise.
  const gate = $derived.by(() => {
    if (router.route.parts[0] === 'invite' && router.route.parts[1]) return 'invite';
    if (!session.ready) return 'loading';
    if (session.error && !session.state) return 'down';
    if (session.state?.setup) return 'setup';
    if (!session.user) return 'login';
    return 'app';
  });

  $effect(() => {
    const p = router.route.path;
    if (gate === 'setup' && p !== '/setup') navigate('/setup' + location.search, { replace: true });
    else if (gate === 'login' && p !== '/login') {
      const next = p === '/' || p === '/setup' ? '' : '?next=' + encodeURIComponent(p + location.search);
      navigate('/login' + next, { replace: true });
    } else if (gate === 'app' && (p === '/login' || p === '/setup' || p === '/')) {
      const next = router.route.query.get('next');
      navigate(next && next.startsWith('/') && !next.startsWith('//') ? next : '/photos', { replace: true });
    }
  });

  $effect(() => {
    document.title = session.state?.name && session.state.name !== 'wirephoto' ? session.state.name + ' · wirephoto' : 'wirephoto';
  });
</script>

{#if gate === 'loading'}
  <div class="shell" aria-busy="true"></div>
{:else if gate === 'down'}
  <div class="shell">
    <div class="empty">
      <Icon name="alert" size={20} />
      <div class="t2">wirephoto cannot be reached: {session.error}</div>
      <button class="btn" type="button" onclick={() => location.reload()}>Try again</button>
    </div>
  </div>
{:else if gate === 'invite'}
  <Invite />
{:else if gate === 'setup'}
  <Setup />
{:else if gate === 'login'}
  <Login />
{:else}
  <Shell />
{/if}
<Toasts />

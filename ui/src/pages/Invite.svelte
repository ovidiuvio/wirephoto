<script lang="ts">
  // Accepting an invitation (1.12.3): /invite/<token>, the link the owner passed on. Choose a password; that signs in.
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { navigate, router } from '../lib/router.svelte';
  import { loadSignedIn, session, signedIn } from '../lib/session.svelte';

  const token = router.route.parts[1] || '';
  let who = $state<{ name: string; display: string } | null>(null);
  let error = $state('');
  let password = $state('');
  let again = $state('');
  let busy = $state(false);

  api.invite(token).then((w) => (who = w), (e) => (error = (e as Error).message));

  async function accept(e: Event) {
    e.preventDefault();
    error = '';
    if (password.length < 10) return void (error = 'A password is at least 10 characters.');
    if (password !== again) return void (error = 'The two passwords are not the same.');
    busy = true;
    try {
      const r = await api.acceptInvite(token, password);
      await loadSignedIn().catch(() => {});
      signedIn(r.user, r.secure);
      navigate('/photos', { replace: true });
    } catch (err) {
      error = (err as Error).message;
      busy = false;
    }
  }
</script>

<div class="shell">
  <header class="tb">
    <div class="tb-brand"><div class="mark"><Icon name="mark" size={20} /></div></div>
    <span class="tb-name">{session.state?.name || 'wirephoto'}</span>
  </header>
  <div class="su">
    <form class="sucard narrow" onsubmit={accept}>
      <div class="sumain">
        {#if who}
          <h2>Welcome, {who.display}</h2>
          <p class="hint" style="margin-top: -6px">You sign in to {location.host} as <span class="mono">{who.name}</span>. Choose your password.</p>
          <input type="text" name="username" autocomplete="username" value={who.name} hidden />
          <div class="field"><label for="iv-p">Password</label><input id="iv-p" class="inp" type="password" autocomplete="new-password" required minlength="10" bind:value={password} /></div>
          <div class="field"><label for="iv-a">Again</label><input id="iv-a" class="inp" type="password" autocomplete="new-password" required bind:value={again} /></div>
          <span class="hint" style="font-size: 11px">At least 10 characters.</span>
          {#if error}<div class="note err" role="alert"><Icon name="alert" /><span>{error}</span></div>{/if}
          <button class="btn pri wide" type="submit" disabled={busy || password.length < 10}>{busy ? 'Signing in…' : 'Set the password and sign in'}</button>
        {:else if error}
          <h2>This invitation does not work</h2>
          <div class="note err" role="alert"><Icon name="alert" /><span>{error}</span></div>
          <p class="hint">Ask whoever sent it for a new link.</p>
          <a class="btn wide" href="/login">Sign in</a>
        {:else}
          <span class="spinner"></span>
        {/if}
      </div>
    </form>
  </div>
</div>

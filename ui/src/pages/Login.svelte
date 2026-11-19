<script lang="ts">
  // Sign-in (docs/proposal-ui.md 1.1). After five failures from an address the server makes people wait, longer each
  // time (429): its `detail` says how long.
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import { loadSignedIn, session, signedIn } from '../lib/session.svelte';
  import { toast } from '../lib/toast.svelte';

  let name = $state('');
  let password = $state('');
  let busy = $state(false);
  let error = $state('');

  const plain = location.protocol === 'http:' && !/^(localhost|127\.0\.0\.1|\[::1\])$/.test(location.hostname);

  async function submit(e: Event) {
    e.preventDefault();
    error = '';
    busy = true;
    try {
      const r = await api.login({ name: name.trim(), password });
      await loadSignedIn().catch(() => {});
      signedIn(r.user, r.secure);
      if (!r.secure) toast({ kind: 'info', title: 'Signed in over plain HTTP', message: 'Your password travelled unencrypted on this connection.' });
    } catch (err) {
      error = (err as Error).message;
      password = '';
    } finally {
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
    <form class="sucard narrow" onsubmit={submit}>
      <div class="sumain">
        <h2>Sign in</h2>
        <p class="hint" style="margin-top: -6px">To {location.host}</p>
        <div class="field"><label for="li-name">Name</label><input id="li-name" class="inp" type="text" autocomplete="username" autocapitalize="none" spellcheck="false" required bind:value={name} /></div>
        <div class="field"><label for="li-pw">Password</label><input id="li-pw" class="inp" type="password" autocomplete="current-password" required bind:value={password} /></div>
        {#if error}<div class="note err" role="alert"><Icon name="alert" /><span>{error}</span></div>{/if}
        {#if plain}<p class="hint" style="font-size: 11px"><Icon name="lock" size={12} /> This connection is not encrypted: the password travels as plain text.</p>{/if}
        <button class="btn pri wide" type="submit" disabled={busy || !name.trim() || !password}>{busy ? 'Signing in…' : 'Sign in'}</button>
        <p class="hint" style="font-size: 11px">No account? The owner of this server makes them.</p>
      </div>
    </form>
  </div>
</div>

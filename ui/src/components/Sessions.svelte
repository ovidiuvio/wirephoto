<script lang="ts">
  // Sign-ins (1.1): device and browser, address, when made and last seen. One's own can be ended one by one or all
  // but this one; an admin ends all of someone's at once.
  import Icon from './Icon.svelte';
  import { api, type Session } from '../lib/api';
  import { ago } from '../lib/format';
  import { fail, toast } from '../lib/toast.svelte';
  import { untrack } from 'svelte';

  let { user = null }: { user?: string | null } = $props();
  const who = untrack(() => user);

  let items = $state<Session[] | null>(null);
  let error = $state('');
  async function load() {
    try {
      items = (await (who ? api.userSessions(who) : api.sessions())).items.sort((a, b) => (a.lastSeen < b.lastSeen ? 1 : -1));
    } catch (e) {
      error = (e as Error).message;
      items = [];
    }
  }
  void load();

  /** "Safari on macOS" from a user agent, roughly; the raw string is in the title. */
  function device(agent?: string | null): string {
    const a = agent || '';
    if (!a) return 'Unknown device';
    const browser = /Edg\//.test(a) ? 'Edge' : /Firefox\//.test(a) ? 'Firefox' : /Chrome\//.test(a) ? 'Chrome' : /Safari\//.test(a) ? 'Safari' : /curl|wirephoto|lith/i.test(a) ? a.split(/[ /]/)[0] : 'A browser';
    const os = /iPhone|iPad/.test(a) ? 'iOS' : /Android/.test(a) ? 'Android' : /Mac OS X|Macintosh/.test(a) ? 'macOS' : /Windows/.test(a) ? 'Windows' : /Linux/.test(a) ? 'Linux' : '';
    return browser + (os ? ' on ' + os : '');
  }
  const secs = (iso: string) => Date.parse(iso) / 1000;

  async function end(s: Session) {
    try {
      await api.endSession(s.id);
      items = (items || []).filter((x) => x.id !== s.id);
      toast({ title: 'Signed out ' + device(s.agent), message: 'That device must sign in again.' });
    } catch (e) {
      fail('Could not end it', e);
    }
  }
  async function endOthers() {
    try {
      const r = who ? await api.endUserSessions(who) : await api.endOtherSessions();
      await load();
      toast({ title: r.ended === 1 ? '1 sign-in ended' : r.ended + ' sign-ins ended', message: who ? 'They must sign in again everywhere.' : 'Only this one is left.' });
    } catch (e) {
      fail('Could not end them', e);
    }
  }
</script>

{#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
{#if items === null}
  <span class="spinner"></span>
{:else}
  <div class="sl">
    {#each items as s (s.id)}
      <div class="srow">
        <div style="min-width: 0">
          <div class="lbl" title={s.agent || ''}><Icon name={/iPhone|Android/.test(s.agent || '') ? 'phone' : 'monitor'} size={14} />{device(s.agent)}{#if s.current}<span class="pill acc">THIS ONE</span>{/if}</div>
          <div class="hint">{s.address || 'unknown address'} · last seen {ago(secs(s.lastSeen))} · signed in {ago(secs(s.created))}</div>
        </div>
        {#if !who && !s.current}<button class="btn sm ghost" type="button" onclick={() => end(s)}>Sign out</button>{/if}
      </div>
    {/each}
    {#if !items.length}<p class="hint" style="padding: 12px 16px">{who ? 'Not signed in anywhere.' : 'No sign-ins.'}</p>{/if}
  </div>
  {#if who ? items.length : items.length > 1}
    <button class="btn sm" type="button" style="margin-top: 8px" onclick={endOthers}>{who ? 'Sign them out everywhere' : 'Sign out everywhere else'}</button>
  {/if}
{/if}

<style>
  .sl {
    border-radius: 8px;
    background: var(--band);
    border: 1px solid var(--border);
  }
</style>

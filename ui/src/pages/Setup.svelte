<script lang="ts">
  // First run (docs/proposal-ui.md 1.1): only while no owner exists, only with the code from the server's log. The
  // Account step makes the owner and signs them in; Folders, Decoding and Access then show what the server found,
  // read-only until those settings move from wirephoto.toml to the UI.
  import Icon from '../components/Icon.svelte';
  import { api, type AdminLibrary, type User } from '../lib/api';
  import { router } from '../lib/router.svelte';
  import { loadSignedIn, signedIn } from '../lib/session.svelte';

  const STEPS = ['Account', 'Folders', 'Decoding', 'Access'];
  let step = $state(0);
  let code = $state(router.route.query.get('code') || '');
  let name = $state('');
  let display = $state('');
  let password = $state('');
  let busy = $state(false);
  let error = $state('');
  let made = $state<{ user: User; secure: boolean } | null>(null);

  let libs = $state<AdminLibrary[] | null>(null);
  let decode = $state<{ gpu: string; ffmpeg: string; heic: string } | null>(null);

  const host = location.host;
  const pwShort = $derived(password.length > 0 && password.length < 10);

  async function makeAccount(e: Event) {
    e.preventDefault();
    error = '';
    if (!code.trim()) {
      error = 'This page needs the code from the server’s log: open the setup link it printed.';
      return;
    }
    if (password.length < 10) {
      error = 'The password needs at least 10 characters.';
      return;
    }
    busy = true;
    try {
      made = await api.setup({ code: code.trim(), name: name.trim(), display: display.trim() || undefined, password });
      step = 1;
      void loadFound();
    } catch (err) {
      error = (err as Error).message;
    } finally {
      busy = false;
    }
  }

  async function loadFound() {
    try {
      libs = (await api.adminLibraries()).items;
    } catch {
      libs = [];
    }
    try {
      const s = await api.status();
      if (s?.server) decode = { gpu: s.server.gpu, ffmpeg: s.server.ffmpeg, heic: s.server.heic_route };
    } catch {
      /* not yet */
    }
  }

  // The server writes its first status a few seconds after starting: asked again while Decoding is shown.
  $effect(() => {
    if (step !== 2 || decode) return;
    const t = setInterval(() => {
      api.status().then((s) => {
        if (s?.server) decode = { gpu: s.server.gpu, ffmpeg: s.server.ffmpeg, heic: s.server.heic_route };
      }, () => {});
    }, 2000);
    return () => clearInterval(t);
  });

  async function open() {
    if (!made) return;
    busy = true;
    signedIn(made.user, made.secure);
    try {
      await loadSignedIn();
    } catch {
      /* the shell loads it again */
    }
    busy = false;
  }

  const gpuOk = $derived(!!decode && !/^off|not|none|failed/i.test(decode.gpu));
  const ffOk = $derived(!!decode && !/not found/i.test(decode.ffmpeg));
</script>

<div class="shell">
  <header class="tb">
    <div class="tb-brand"><div class="mark"><Icon name="mark" size={20} /></div></div>
    <span class="tb-name">wirephoto</span>
    <span class="t3" style="font-size: 12px">Setting up {host}</span>
  </header>
  <div class="su">
    <div class="sucard">
      <nav class="steps" aria-label="Setup steps">
        <div style="font-size: 15px; font-weight: 600; padding: 4px 8px 2px">Welcome</div>
        <p class="hint" style="margin: 0 8px 12px">Four steps; skip any and finish it later in Settings. This page works only with the code from the server’s log.</p>
        {#each STEPS as s, k}
          <button class="st" class:on={k === step} class:done={k < step || (k === 0 && !!made)} type="button" disabled={!made && k > 0} onclick={() => { if (made && k > 0) step = k; }}>
            <span class="n">{#if k === 0 && made}<Icon name="check" size={12} stroke={3} />{:else}{k + 1}{/if}</span>{s}
          </button>
        {/each}
      </nav>
      <div class="sumain">
        {#if step === 0}
          <form style="display: contents" onsubmit={makeAccount}>
            <h2>Your account</h2>
            <p class="lead" style="margin: 0">You are the owner: you can do everything, including emptying the trash. Others get accounts from you later, with the access you choose.</p>
            {#if !router.route.query.get('code')}
              <div class="field"><label for="su-code">Setup code</label><input id="su-code" class="inp mono" type="text" autocomplete="off" bind:value={code} placeholder="From the link in the server’s log" /></div>
            {/if}
            <div class="field"><label for="su-name">Name</label><input id="su-name" class="inp" type="text" autocomplete="username" autocapitalize="none" spellcheck="false" required bind:value={name} placeholder="What you sign in with" /></div>
            <div class="field"><label for="su-display">Shown as <span class="t3" style="font-weight: 400">(optional)</span></label><input id="su-display" class="inp" type="text" autocomplete="name" bind:value={display} placeholder={name || 'Your name as others see it'} /></div>
            <div class="field"><label for="su-pw">Password</label><input id="su-pw" class="inp" type="password" autocomplete="new-password" required minlength="10" bind:value={password} /></div>
            <span class="hint" style="font-size: 11px" class:err-text={pwShort}>At least 10 characters. A passkey can be added afterwards.</span>
            {#if error}<div class="note err" role="alert"><Icon name="alert" /><span>{error}</span></div>{/if}
            <div class="mfoot">
              <button class="btn pri" type="submit" disabled={busy || !name.trim() || password.length < 10}>{busy ? 'Making your account…' : 'Continue'}</button>
            </div>
          </form>
        {:else if step === 1}
          <h2>Folders to serve</h2>
          <p class="lead" style="margin: 0">Each library is a folder wirephoto serves; its files stay exactly where they are. For now they are the <span class="mono">[[library]]</span> blocks of wirephoto.toml; picking mounted folders here comes with the library settings.</p>
          {#if libs === null}
            <div class="hint"><span class="spinner" style="display: inline-block; vertical-align: -3px; margin-right: 8px"></span>Reading the libraries…</div>
          {:else if libs.length === 0}
            <div class="note"><Icon name="alert" /><span>No libraries yet. Add a <span class="mono">[[library]]</span> block with an <span class="mono">id</span>, a <span class="mono">name</span> and a <span class="mono">path</span> to wirephoto.toml and restart.</span></div>
          {:else}
            {#each libs as l (l.id)}
              <div class="probe">
                <Icon name="server" />
                <div class="grow"><b>{l.name} <span class="t3 mono" style="font-weight: 400">{l.id}</span></b><span class="mono ell">{l.path}</span><span>{l.readOnly ? 'Read-only · ' : ''}{l.watch === 'live' ? 'Watching for changes' : 'Polling for changes'} · trash kept {l.trashDays ? l.trashDays + ' days' : 'until emptied by hand'}{l.offline ? ' · offline: ' + l.offline : ''}</span></div>
                {#if l.readOnly}<span class="pill">READ-ONLY</span>{/if}
              </div>
            {/each}
          {/if}
          <div class="note"><Icon name="alert" /><span>Not listed? The container can only see what docker-compose.yml mounts. Add a line like <span class="mono">- /volume1/photos:/photos</span> under volumes, a library for it in wirephoto.toml, and restart.</span></div>
        {:else if step === 2}
          <h2>Decoding</h2>
          <p class="lead" style="margin: 0">What wirephoto found on this machine when it started.</p>
          {#if decode}
            <div class="probe"><Icon name={gpuOk ? 'checkCircle' : 'info'} class={gpuOk ? '' : 't2'} /><div><b>GPU</b><span>{decode.gpu}</span></div></div>
            <div class="probe"><Icon name={ffOk ? 'checkCircle' : 'alert'} /><div><b>ffmpeg</b><span>{decode.ffmpeg}{ffOk ? '' : ': videos get no posters or durations until it is installed.'}</span></div></div>
            <div class="probe"><Icon name="info" /><div><b>HEIC</b><span>{decode.heic}</span></div></div>
          {:else}
            <div class="hint">The server is still starting; this shows in Overview once it has.</div>
          {/if}
          <p class="hint">The GPU is off unless <span class="mono">[decode] gpu = "on"</span> is set in wirephoto.toml. Changes take effect after a restart.</p>
        {:else}
          <h2>Access</h2>
          <p class="lead" style="margin: 0">Browser apps like lith, served over https://, can only reach an https:// server.</p>
          {#if made?.secure}
            <div class="probe"><Icon name="lock" /><div><b>This connection is encrypted</b><span>Browsers and apps on https:// can reach this server.</span></div></div>
          {:else}
            <div class="note"><Icon name="alert" /><span>Plain HTTP: the web UI works on this network, but your password travels unencrypted and lith on https:// will not be able to connect. Give wirephoto a certificate (<span class="mono">[tls]</span> in wirephoto.toml, from ACME or <span class="mono">tailscale cert</span>) or put a TLS-terminating proxy in front.</span></div>
          {/if}
          <p class="hint">Apps connect with keys: make one in Settings › Keys, with a preset for lith, lithmakase, scripts, photo frames and phones.</p>
        {/if}
        {#if step > 0}
          <div class="mfoot">
            {#if step > 1}<button class="btn ghost" type="button" onclick={() => step--}>Back</button>{/if}
            {#if step < 3}
              <button class="btn ghost" type="button" onclick={() => step++}>Skip</button>
              <button class="btn pri" type="button" onclick={() => step++}>Continue</button>
            {:else}
              <button class="btn pri" type="button" disabled={busy} onclick={open}>Open wirephoto</button>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  </div>
</div>

<script lang="ts">
  // Server settings (1.12): a group at a time, each setting a row with what it does and where its value comes from:
  // the default, set here, or 🔒 wirephoto.toml (locked here until removed from the file). Settings that take a restart
  // say so and offer Restart now; file-only ones are shown, not changed.
  import Icon from '../../components/Icon.svelte';
  import { api, type SettingItem, type Settings } from '../../lib/api';
  import { fail, toast } from '../../lib/toast.svelte';
  import { SECTIONS } from '../../lib/settings';

  let { section }: { section: string } = $props();


  let data = $state<Settings | null>(null);
  let error = $state('');
  async function load() {
    try {
      data = await api.settings();
    } catch (e) {
      error = (e as Error).message;
    }
  }
  void load();

  const sec = $derived(SECTIONS[section] || SECTIONS.network);
  const rows = $derived.by(() => {
    if (!data) return [];
    const known = sec.keys.map((k) => data!.items.find((i) => i.key === k)).filter(Boolean) as SettingItem[];
    // Settings the server knows but this page did not place: shown in Server, so none is hidden.
    if (section === 'server') {
      const placed = new Set(Object.values(SECTIONS).flatMap((s) => s.keys));
      known.push(...data.items.filter((i) => !placed.has(i.key)));
    }
    return known;
  });

  // ---- editing ----
  let drafts = $state<Record<string, string>>({});
  let saving = $state<string | null>(null);
  const show = (s: SettingItem, v: unknown): string => {
    if (v === null || v === undefined || v === '') return '';
    // Sizes in the file's own units (50GB is 50 × 2³⁰ bytes, as wirephoto.toml reads it).
    if (s.kind === 'size' && typeof v === 'number') {
      const u = [['TB', 2 ** 40], ['GB', 2 ** 30], ['MB', 2 ** 20], ['KB', 2 ** 10]] as const;
      for (const [name, m] of u) if (v >= m) return +(v / m).toFixed(v % m ? 1 : 0) + name;
      return v + 'B';
    }
    if (s.kind === 'list' && Array.isArray(v)) return v.join(', ');
    return String(v);
  };
  const locked = (s: SettingItem) => s.source === 'toml' || s.applies === 'file-only';

  async function set(s: SettingItem, value: unknown) {
    saving = s.key;
    try {
      data = await api.setSettings({ [s.key]: value });
      delete drafts[s.key];
      const now = data.items.find((i) => i.key === s.key);
      toast({ title: value === null ? s.key + ' back to its default' : 'Saved ' + s.key, message: now?.applies === 'restart' ? 'Takes effect after a restart.' : 'In effect now.' });
    } catch (e) {
      fail('Could not change ' + s.key, e);
    } finally {
      saving = null;
    }
  }

  function commit(s: SettingItem) {
    const t = drafts[s.key];
    if (t === undefined) return;
    let v: unknown = t.trim();
    if (s.kind === 'int') v = t.trim() === '' ? null : parseInt(t, 10);
    else if (s.kind === 'size') v = t.trim() === '' ? null : /^\d+$/.test(t.trim()) ? +t.trim() : t.trim().replace(/\s+/g, '');
    else if (s.kind === 'list') v = t.split(/[,\n]/).map((x) => x.trim()).filter(Boolean);
    void set(s, v);
  }

  // ---- restart ----
  let restarting = $state(false);
  async function restart() {
    try {
      await api.restart();
      restarting = true;
      // Back when /healthz answers again (and after it went away, or 30 s at most).
      const t0 = Date.now();
      await new Promise((r) => setTimeout(r, 1500));
      for (;;) {
        try {
          const r = await fetch('/healthz', { cache: 'no-store' });
          if (r.ok) break;
        } catch {
          /* still down */
        }
        if (Date.now() - t0 > 120000) break;
        await new Promise((r) => setTimeout(r, 1000));
      }
      restarting = false;
      await load();
      toast({ title: 'wirephoto restarted', message: 'The new settings are in effect.' });
    } catch (e) {
      restarting = false;
      fail('Could not restart', e);
    }
  }

  // ---- certificate (Network) ----
  let tls = $state<{ enabled: boolean; subject?: string; issuer?: string; notBefore?: string; notAfter?: string; reloadable?: boolean } | null>(null);
  $effect(() => {
    if (section === 'network') api.tls().then((t) => (tls = t), () => (tls = { enabled: false }));
  });
  let certText = $state('');
  let keyText = $state('');
  let certBusy = $state(false);
  async function readFile(e: Event, to: 'cert' | 'key') {
    const f = (e.currentTarget as HTMLInputElement).files?.[0];
    if (!f) return;
    const t = await f.text();
    if (to === 'cert') certText = t;
    else keyText = t;
  }
  async function putCert() {
    certBusy = true;
    try {
      const r = await api.putTls(certText, keyText);
      certText = keyText = '';
      tls = await api.tls();
      toast({ title: 'Certificate replaced', message: (r.subject || '') + (r.notAfter ? ' · until ' + new Date(r.notAfter).toLocaleDateString() : '') + ' · no restart needed.' });
    } catch (e) {
      fail('Could not use this certificate', e);
    } finally {
      certBusy = false;
    }
  }
</script>

<h1 class="h1">{sec.title}</h1>
<p class="lead">{sec.lead}</p>
{#if error}<div class="note err"><Icon name="alert" /><span>{error}</span></div>{/if}
{#if restarting}
  <div class="banner"><Icon name="refresh" /><span class="grow">Restarting… requests in flight are finished first. This page reconnects by itself.</span><span class="spinner"></span></div>
{:else if data?.restartNeeded}
  <div class="banner">
    <Icon name="refresh" />
    <span class="grow">Some changes take effect after a restart.{data.restart ? '' : ' Restart wirephoto yourself (docker restart wirephoto): restarting from here is off ([admin] restart = false).'}</span>
    {#if data.restart}<button class="btn pri sm" type="button" onclick={restart}>Restart now</button>{/if}
  </div>
{/if}

{#if !data}
  {#if !error}<span class="spinner"></span>{/if}
{:else}
  <div class="card">
    {#each rows as s (s.key)}
      <div class="srow">
        <div style="min-width: 0">
          <div class="lbl">
            <span class="mono" style="font-size: 12.5px">{s.key}</span>
            {#if s.source === 'toml'}<span class="src toml" title="Set in wirephoto.toml: change it there"><Icon name="lock" size={12} />wirephoto.toml</span>{:else if s.source === 'ui'}<span class="src here">set here</span>{:else}<span class="src">default</span>{/if}
            {#if s.applies === 'restart'}<span class="pill" title="Takes effect after a restart">RESTART</span>{/if}
            {#if s.applies === 'file-only'}<span class="pill" title="Only in wirephoto.toml">FILE ONLY</span>{/if}
            {#if s.pending}<span class="pill warn">WAITING FOR A RESTART</span>{/if}
          </div>
          <div class="hint">{s.help}{s.default !== null && s.default !== undefined && s.default !== '' && s.kind !== 'bool' ? ' Default: ' + show(s, s.default) + '.' : ''}</div>
        </div>
        <div class="ctl">
          {#if s.kind === 'bool'}
            <button class="tog" class:on={!!s.value} type="button" role="switch" aria-checked={!!s.value} aria-label={s.key} disabled={locked(s) || saving === s.key} onclick={() => set(s, !s.value)}></button>
          {:else if s.kind === 'choice'}
            <div class="seg" role="group" aria-label={s.key}>
              {#each s.choices as c (c)}<button class:on={s.value === c} type="button" disabled={locked(s) || saving === s.key} onclick={() => set(s, c)}>{c}</button>{/each}
            </div>
          {:else if locked(s)}
            <span class="mono t2 ell" style="max-width: 280px" title={show(s, s.value)}>{show(s, s.value) || '—'}</span>
          {:else}
            <input class="inp" class:mono={s.kind === 'path' || s.kind === 'list' || s.kind === 'text'} style="width: 240px" type="text" value={drafts[s.key] ?? show(s, s.value)} placeholder={show(s, s.default) || 'None'} aria-label={s.key} oninput={(e) => (drafts[s.key] = (e.currentTarget as HTMLInputElement).value)} onkeydown={(e) => { if (e.key === 'Enter') commit(s); }} onblur={() => commit(s)} />
          {/if}
          {#if s.source === 'ui' && !locked(s)}<button class="ibtn" type="button" aria-label="Back to the default" title="Back to the default" onclick={() => set(s, null)}><Icon name="restore" size={14} /></button>{/if}
        </div>
      </div>
    {/each}
  </div>
{/if}

{#if section === 'network' && tls}
  <h2 class="h2">HTTPS certificate</h2>
  <div class="card">
    {#if !tls.enabled}
      <div class="srow"><div><div class="lbl">HTTPS is off</div><div class="hint">Turn it on with a [tls] section in wirephoto.toml (a certificate and key, from ACME or tailscale cert), or put a TLS-terminating proxy in front. Browser apps on https:// can only reach an https:// server.</div></div></div>
    {:else}
      <div class="srow"><div><div class="lbl">{tls.subject || 'Certificate'}</div><div class="hint">Issued by {tls.issuer || '—'} · valid {tls.notBefore ? new Date(tls.notBefore).toLocaleDateString() : ''} to {tls.notAfter ? new Date(tls.notAfter).toLocaleDateString() : ''}</div></div>{#if tls.notAfter && new Date(tls.notAfter).getTime() - Date.now() < 21 * 864e5}<span class="pill warn">EXPIRES SOON</span>{:else}<span class="pill ok">VALID</span>{/if}</div>
      <div class="srow" style="align-items: flex-start">
        <div style="flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 8px">
          <div class="lbl">Replace it</div>
          <div class="hint">PEM files. Used at once{tls.reloadable === false ? ' after a restart' : ', no restart needed'}.</div>
          <label class="file">Certificate <input type="file" accept=".pem,.crt,.cer,text/plain" onchange={(e) => readFile(e, 'cert')} />{certText ? ' ✓' : ''}</label>
          <label class="file">Key <input type="file" accept=".pem,.key,text/plain" onchange={(e) => readFile(e, 'key')} />{keyText ? ' ✓' : ''}</label>
        </div>
        <button class="btn sm pri" type="button" disabled={certBusy || !certText || !keyText} onclick={putCert}>Use it</button>
      </div>
    {/if}
  </div>
{/if}

{#if section === 'server'}
  <p class="hint" style="margin-top: 14px">
    <a class="acc" href="/v1/admin/settings/export" download="wirephoto.toml" data-external>Export the effective configuration as wirephoto.toml</a>
    {#if data?.restart && !data.restartNeeded}· <button class="linkish" type="button" onclick={restart}>Restart wirephoto</button>{/if}
  </p>
{/if}

<style>
  .ctl {
    display: flex;
    gap: 6px;
    align-items: center;
    flex: none;
  }
  .src.here {
    background: rgba(var(--accent-rgb), 0.14);
    color: var(--accent-hover);
  }
  .src.toml {
    background: rgba(255, 179, 64, 0.1);
    color: #ffc46b;
  }
  .file {
    font-size: 12px;
    color: var(--text-2);
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .linkish {
    border: 0;
    background: none;
    padding: 0;
    color: var(--accent-hover);
    font: inherit;
  }
  @media (max-width: 767px) {
    .srow {
      flex-direction: column;
      align-items: flex-start;
    }
  }
</style>

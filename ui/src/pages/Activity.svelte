<script lang="ts">
  // Activity (1.13): the audit trail as a table (`wirephoto audit`), filtered by time, who and what.
  import Icon from '../components/Icon.svelte';
  import { api, type AuditRow } from '../lib/api';
  import { clock, n } from '../lib/format';
  import { router, setQuery } from '../lib/router.svelte';
  import { ui } from '../lib/ui.svelte';

  const SPANS = [
    { id: '3600', label: 'Hour' },
    { id: '86400', label: 'Day' },
    { id: '604800', label: 'Week' },
    { id: '2592000', label: '30 days' },
    { id: '31536000', label: 'Year' },
  ];

  const since = $derived(router.route.query.get('since') || '86400');
  const who = $derived(router.route.query.get('who') || '');
  const op = $derived(router.route.query.get('op') || '');

  let rows = $state<AuditRow[] | null>(null);
  let error = $state<string | null>(null);
  let whoText = $state(router.route.query.get('who') || '');
  let ops = $state<string[]>([]);
  let errorsOnly = $state(false);

  async function load() {
    error = null;
    try {
      const r = await api.audit({ since: +since, who: who || undefined, op: op || undefined, limit: 2000 });
      rows = r.items.slice().sort((a, b) => b.time - a.time);
      ops = [...new Set([...ops, ...rows.map((x) => x.op)])].sort();
    } catch (e) {
      error = (e as Error).message;
      rows = [];
    }
  }

  $effect(() => {
    void since;
    void who;
    void op;
    rows = null;
    void load();
  });

  $effect(() => {
    ui.scope = { name: 'Activity', count: rows ? n(rows.length) + ' entries' : '' };
  });

  let t = 0;
  function typed() {
    clearTimeout(t);
    t = window.setTimeout(() => setQuery({ who: whoText.trim() || null }), 350);
  }

  const shown = $derived(rows ? (errorsOnly ? rows.filter((r) => r.status >= 400) : rows) : []);
</script>

<div class="scroll">
  <div class="page">
    <div style="display: flex; align-items: flex-start; gap: 12px; flex-wrap: wrap">
      <div class="grow">
        <h1 class="h1">Activity</h1>
        <p class="lead" style="margin: 0">Changes made through the API, refused requests, key changes, and what the server deleted itself. Kept as long as <span class="mono">[log] audit_days</span> says.</p>
      </div>
      <button class="btn sm" type="button" onclick={load}><Icon name="refresh" size={14} />Refresh</button>
    </div>
    <div style="display: flex; gap: 10px; align-items: center; flex-wrap: wrap">
      <div class="seg" role="group" aria-label="Since">
        {#each SPANS as s (s.id)}<button class:on={since === s.id} type="button" onclick={() => setQuery({ since: s.id === '86400' ? null : s.id })}>{s.label}</button>{/each}
      </div>
      <input class="inp" style="width: 200px; height: 28px" type="search" placeholder="Who: a person or key" aria-label="Who" bind:value={whoText} oninput={typed} />
      <select class="sel-f" aria-label="What" value={op} onchange={(e) => setQuery({ op: (e.currentTarget as HTMLSelectElement).value || null })}>
        <option value="">Everything</option>
        {#each ops as o (o)}<option value={o}>{o}</option>{/each}
        {#if op && !ops.includes(op)}<option value={op}>{op}</option>{/if}
      </select>
      <label class="check" style="display: flex; gap: 8px; align-items: center; font-size: 12px; color: var(--text-2)">
        <button class="tog" class:on={errorsOnly} type="button" role="switch" aria-checked={errorsOnly} aria-label="Refused and failed only" onclick={() => (errorsOnly = !errorsOnly)}></button>Refused and failed only
      </label>
    </div>
    <section class="card">
      {#if error}
        <div class="note err" style="margin: 12px"><Icon name="alert" /><span>{error}</span></div>
      {:else if !rows}
        <div class="empty" style="padding: 32px"><span class="spinner"></span></div>
      {:else if !shown.length}
        <p class="t3" style="padding: 24px; text-align: center; font-size: 12px">Nothing matches{who || op || errorsOnly ? ' these filters' : ' in this time'}.</p>
      {:else}
        <div class="tbl-box">
          <table class="tbl">
            <thead><tr><th>When</th><th>Who</th><th class="hide-s">Client</th><th>What</th><th>Detail</th><th class="r">Status</th><th class="r hide-s">Time</th></tr></thead>
            <tbody>
              {#each shown as a, k (k)}
                <tr>
                  <td class="num" style="white-space: nowrap">{clock(a.time)}</td>
                  <td style="white-space: nowrap">{#if a.user}{a.user}{/if}{#if a.key}<span class="t2">{a.user ? ' · ' : ''}key {a.key}</span>{/if}{#if !a.user && !a.key}<span class="t3">server</span>{/if}</td>
                  <td class="t3 mono hide-s">{a.client || ''}</td>
                  <td style="white-space: nowrap"><button class="opbtn" type="button" title="Only {a.op}" onclick={() => setQuery({ op: a.op })}>{a.op}</button></td>
                  <td class="t2"><span class="ell" style="display: block; max-width: 560px" title={(a.detail || '') + (a.path ? '\n' + a.path : '')}>{a.detail || a.path || ''}</span></td>
                  <td class="r" class:err-text={a.status >= 400}>{a.status || '—'}</td>
                  <td class="r t3 hide-s">{a.ms} ms</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </section>
  </div>
</div>

<style>
  .opbtn {
    border: 0;
    background: none;
    padding: 0;
    color: inherit;
    font-size: inherit;
  }
  .opbtn:hover {
    color: var(--accent-hover);
  }
</style>

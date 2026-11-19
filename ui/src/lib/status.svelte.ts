// The server's status (GET /v1/admin/status: `wirephoto status --json`), for owners and admins: polled every 2 s while
// Overview is open, every 15 s otherwise for the toolbar's ring and bell, never while the tab is hidden. Reading it
// does not count as API activity on the server.

import { api } from './api';
import { isAdmin } from './session.svelte';

export interface Stages {
  state: string;
  listed: number;
  list_rate: number;
  files: number;
  facts_pending: number;
  facts_rate: number;
  previews_done: number;
  previews_pending: number;
  previews_failed: number;
  not_previewable: number;
  previews_rate: number;
  pregenerate: boolean;
  hashes_pending: number;
  hash_failed: number;
  hashes_rate: number;
}

export interface LibStatus {
  id: string;
  name: string;
  path: string;
  watching: boolean;
  poll_seconds: number;
  progress: string;
  contents?: {
    folders: number; images: number; raws: number; videos: number; others: number; bytes: number;
    trash_files: number; trash_bytes: number; duplicate_sets: number; duplicate_copies: number; duplicate_bytes: number;
  } | null;
  stages?: Stages | null;
  watch_note: string;
  watched_folders: number;
  read_only: boolean;
  offline?: string | null;
  held?: [number, number, number] | null;
}

export interface RequestKind {
  kind: string; count: number; client_errors: number; server_errors: number; not_cached: number;
  bytes: number; bytes_in: number; p50_ms: number; p95_ms: number; max_ms: number;
}

export interface Snapshot {
  version: string;
  started: number;
  time: number;
  libraries: LibStatus[];
  times: { kind: string; count: number; mean_ms: number; p50_ms: number; p95_ms: number; max_ms: number }[];
  served_memory: number;
  served_disk: number;
  rendered: number;
  cache_bytes: number;
  cache_budget: number;
  workers: number;
  background: number;
  workers_started: number;
  workers_lost: number;
  gpu: string;
  gpu_decoded: number;
  gpu_fell_back: number;
  requests: RequestKind[];
  previews_by_size: { size: number; memory: number; disk: number; from_cached: number; rendered: number; not_cached: number }[];
  cache_sizes: { size: number; count: number; bytes: number }[];
  memory_cache: [number, number, number];
  uploads: { open: number; opened: number; completed: number; abandoned: number; expired: number; bytes: number };
  renders: {
    purpose: string; kind: string; decoder: string; size: number; count: number; failed: number; fell_back: number;
    p50_ms: number; p95_ms: number; max_ms: number; mean_ms: number; wait_ms: number; decode_ms: number; finish_ms: number; other_ms: number;
  }[];
  problems: { time: number; level: string; target: string; message: string; repeats: number }[];
  ffmpeg: string;
  heic_route: string;
  change_feeds: number;
  evicted_bytes: number;
  yielding: boolean;
  yield_seconds: number;
  pregenerate: boolean;
}

export interface Live {
  now: number;
  running: boolean;
  paused: boolean;
  listen: string;
  tls: boolean;
  processes: { role: string; processes: number; cpu_percent: number; cpu_secs: number; rss: number }[] | null;
  data_dir: string;
  data_disk: [number, number] | null;
  index_bytes: number;
  wal_bytes: number;
  cache_file_bytes: number;
  logs_bytes: number;
  unfinished_upload_bytes: number;
  library_disks: ([number, number] | null)[];
  keys: { name: string; scope: string; origin?: string | null; libraries?: string[] | null; last_used?: number | null }[];
}

export interface Sample {
  t: number;
  requests: number;
  bytes: number;
  p95: number;
}

export const status = $state<{
  server: Snapshot | null;
  live: Live | null;
  starting: boolean;
  error: string | null;
  /** The last minutes, one sample per poll: for the sparklines and the per-second rates. */
  history: Sample[];
  /** Requests and bytes a second between the last two samples. */
  rps: number;
  bps: number;
}>({ server: null, live: null, starting: false, error: null, history: [], rps: 0, bps: 0 });

let timer = 0;
let fast = 0;

/** Background work in one figure: previews and hashing done across libraries, or null when there is none. */
export function backgroundWork(s: Snapshot | null): { pct: number; label: string } | null {
  if (!s) return null;
  let done = 0;
  let total = 0;
  let hashPending = 0;
  let files = 0;
  let scanning = false;
  for (const l of s.libraries) {
    const st = l.stages;
    if (!st) continue;
    if (st.state === 'scanning') scanning = true;
    if (st.pregenerate) {
      done += st.previews_done + st.not_previewable;
      total += st.previews_done + st.previews_pending + st.previews_failed + st.not_previewable;
    }
    hashPending += st.hashes_pending;
    files += st.files;
  }
  const previews = total ? Math.floor((100 * done) / total) : 100;
  const hashing = files ? Math.floor((100 * (files - hashPending)) / files) : 100;
  if (!scanning && previews >= 100 && hashing >= 100) return null;
  const parts = [];
  if (scanning) parts.push('reading folders');
  if (previews < 100) parts.push('previews ' + previews + '%');
  if (hashing < 100) parts.push('hashing ' + hashing + '%');
  const label = parts.join(' · ');
  return { pct: Math.min(previews, hashing), label: label.charAt(0).toUpperCase() + label.slice(1) };
}

async function poll() {
  clearTimeout(timer);
  if (!isAdmin()) return;
  if (document.visibilityState === 'visible') {
    try {
      const v = await api.status();
      if (v && v.starting) {
        status.starting = true;
      } else if (v) {
        status.starting = false;
        status.server = v.server;
        status.live = v.live;
        sample(v.server);
      }
      status.error = null;
    } catch (e) {
      status.error = (e as Error).message;
    }
  }
  timer = window.setTimeout(poll, fast > 0 ? 2000 : 15000);
}

function sample(s: Snapshot) {
  const requests = s.requests.reduce((n, r) => n + r.count, 0);
  const bytes = s.requests.reduce((n, r) => n + r.bytes, 0);
  const p95 = Math.max(0, ...s.requests.filter((r) => r.kind.startsWith('preview')).map((r) => r.p95_ms));
  const prev = status.history[status.history.length - 1];
  const t = Date.now() / 1000;
  if (prev && t > prev.t) {
    status.rps = Math.max(0, (requests - prev.requests) / (t - prev.t));
    status.bps = Math.max(0, (bytes - prev.bytes) / (t - prev.t));
  }
  status.history = [...status.history.slice(-59), { t, requests, bytes, p95 }];
}

/** Starts polling (slowly), for the toolbar. */
export function startStatus() {
  if (!isAdmin()) return;
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') void poll();
  });
  void poll();
}

/** While a page that shows the status is open: every 2 s. Returns the function that ends it. */
export function watchStatus(): () => void {
  fast++;
  void poll();
  return () => {
    fast = Math.max(0, fast - 1);
  };
}

export function stopStatus() {
  clearTimeout(timer);
  status.server = null;
  status.live = null;
  status.history = [];
}

// Sending uploads: lith's transfers.js engine against this server (docs/proposal-ui.md 1.9). Three lanes each take
// the next file; the few after it are prepared while they work:
//
//   hash    SHA-256 in a worker (secure contexts only; files over HASH_MAX are not hashed)
//   folder  the file's subfolder found or made under the destination, so a dropped folder keeps its shape
//   check   what the libraries already hold, by hash, a few files to a /v1/batch: skipped when the folder has it,
//           copied on the server when another folder does
//   send    the rest through tus (resumable: a dropped connection or a reload goes on from what arrived), retried
//
// Nothing is overwritten: a taken name gets the next free one, identical bytes are not stored twice in a folder.

import * as tus from 'tus-js-client';
import { api, ApiError, get, type Entry } from '../api';
import { navigate } from '../router.svelte';
import { libraryById, session } from '../session.svelte';
import { toast } from '../toast.svelte';
import { DONE, files, save, transfers, type Dest, type Item, type Job } from '../transfers.svelte';
import type { Picked } from './files';

const PARALLEL = 3;
const AHEAD = 4;
const CHECK_BATCH = 25;
const CHECK_MS = 60;
const RETRIES = 2;
const HASH_PARALLEL = 2;
const HASH_MAX = 512 * 1024 * 1024;
const STALL_SENDING_MS = 45000;
const TUS_ANSWER_MS = 15000;
const CREATE_WITH_DATA_MAX = 32 * 1024 * 1024;

const uid = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 7);
const dirOf = (rel: string) => rel.split('/').slice(0, -1).join('/');
const baseOf = (rel: string) => rel.split('/').pop() || rel;

class Cancelled extends Error {
  name = 'AbortError';
}

interface Found {
  where: 'here' | 'elsewhere';
  name: string;
  entry: Entry;
}

/** What a running job needs and the page cannot keep: its controller, folders made, checks waiting. */
interface Run {
  abort: AbortController;
  pausing: boolean;
  folders: Map<string, Promise<string>>;
  checks: Map<string, { folder: string; items: { it: Item; resolve: (f: Found | null) => void; reject: (e: unknown) => void }[]; timer: number }>;
  ready: Map<Item, Promise<Found | null>>;
  folderOf: Map<Item, string>;
  copyOf: Map<Item, Entry | null>;
  root: string;
}
const runs = new Map<string, Run>();

// ---- hashing -------------------------------------------------------------------------------------------------

let worker: Worker | null | undefined;
let hashSeq = 0;
let hashActive = 0;
const hashWaiting = new Map<number, { resolve: (h: string) => void; reject: (e: Error) => void }>();
const hashQueue: { file: File; resolve: (h: string | null) => void }[] = [];
const hashCache = new Map<string, Promise<string | null>>();

async function digestHere(file: File): Promise<string> {
  const d = await crypto.subtle.digest('SHA-256', await file.arrayBuffer());
  return Array.from(new Uint8Array(d), (b) => b.toString(16).padStart(2, '0')).join('');
}

function digestInWorker(file: File): Promise<string> {
  if (worker === undefined) {
    try {
      worker = new Worker(new URL('./hash.worker.ts', import.meta.url), { type: 'module' });
      worker.onmessage = (e: MessageEvent<{ id: number; hex?: string; error?: string }>) => {
        const w = hashWaiting.get(e.data.id);
        hashWaiting.delete(e.data.id);
        if (!w) return;
        if (e.data.error || !e.data.hex) w.reject(new Error(e.data.error || 'no hash'));
        else w.resolve(e.data.hex);
      };
      worker.onerror = () => {
        worker = null;
        hashWaiting.forEach((w) => w.reject(new Error('the hashing worker stopped')));
        hashWaiting.clear();
      };
    } catch {
      worker = null;
    }
  }
  if (!worker) return digestHere(file);
  return new Promise<string>((resolve, reject) => {
    const id = ++hashSeq;
    hashWaiting.set(id, { resolve, reject });
    worker!.postMessage({ id, file });
  }).catch(() => digestHere(file));
}

function sha256Hex(file: File): Promise<string | null> {
  if (file.size > HASH_MAX || typeof crypto === 'undefined' || !crypto.subtle) return Promise.resolve(null);
  const key = file.name + '|' + file.size + '|' + file.lastModified;
  const hit = hashCache.get(key);
  if (hit) return hit;
  const p = new Promise<string | null>((resolve) => hashQueue.push({ file, resolve }));
  hashCache.set(key, p);
  pumpHashes();
  return p;
}

function pumpHashes() {
  while (hashActive < HASH_PARALLEL && hashQueue.length) {
    const { file, resolve } = hashQueue.shift()!;
    hashActive++;
    digestInWorker(file)
      .then(resolve, () => resolve(null))
      .finally(() => {
        hashActive--;
        pumpHashes();
      });
  }
}

// ---- the rate, for the drawer and the bottom bar --------------------------------------------------------------

let sentTotal = 0;
const window_: { t: number; bytes: number }[] = [];
function tick(delta: number) {
  sentTotal += delta;
  const t = performance.now();
  window_.push({ t, bytes: sentTotal });
  while (window_.length && t - window_[0].t > 5000) window_.shift();
  if (window_.length > 1) {
    const a = window_[0];
    const b = window_[window_.length - 1];
    transfers.rate = (b.bytes - a.bytes) / ((b.t - a.t) / 1000 || 1);
  }
}

// ---- jobs ---------------------------------------------------------------------------------------------------

export function add(picked: Picked[], dest: Dest, title?: string): Job {
  if (!picked.length) throw new Error('Nothing to upload: no files.');
  const id = uid();
  const map = new Map<string, File>();
  const items: Item[] = picked.map((p) => {
    map.set(p.rel, p.file);
    return { rel: p.rel, name: baseOf(p.rel), size: p.file.size, mtime: p.file.lastModified, state: 'waiting', sent: 0 };
  });
  files.set(id, map);
  const top = picked[0].rel.split('/');
  const job: Job = {
    id,
    created: Date.now(),
    state: 'waiting',
    title:
      title ||
      (top.length > 1 && picked.every((e) => e.rel.split('/')[0] === top[0])
        ? top[0]
        : items.length === 1
          ? items[0].name
          : items[0].name + ' + ' + (items.length - 1)),
    where: dest.where,
    dest,
    items,
  };
  transfers.jobs = [job, ...transfers.jobs];
  save();
  pump();
  return transfers.jobs[0];
}

function pump() {
  if (transfers.jobs.some((j) => j.state === 'running')) return;
  const next = [...transfers.jobs].reverse().find((j) => j.state === 'waiting');
  if (next) void run(next);
}

function check(r: Run) {
  if (r.abort.signal.aborted) throw new Cancelled('Cancelled');
}

/** The default target: POST /v1/uploads/target, else the folder path under the library's root, made as needed. */
async function resolveDest(job: Job, r: Run): Promise<string> {
  if (job.dest.folder) return job.dest.folder;
  try {
    const t = await api.uploadTarget({});
    job.dest.folder = t.folder;
    job.dest.library = t.library;
    return t.folder;
  } catch (e) {
    if (!(e instanceof ApiError) || e.status !== 404) throw e;
  }
  const lib = job.dest.library ? libraryById(job.dest.library) : null;
  if (!lib) throw new Error('No library to upload into: you may not write to any.');
  let folder = lib.root;
  for (const name of job.dest.makePath || []) {
    check(r);
    folder = await findOrMake(folder, name);
  }
  job.dest.folder = folder;
  return folder;
}

async function findOrMake(parent: string, name: string): Promise<string> {
  const kids = await api.entriesAll({ parent, kind: 'folder' });
  const hit = kids.find((k) => k.name === name && !k.trashed);
  if (hit) return hit.id;
  return (await api.createFolder(parent, name)).id;
}

async function run(job: Job) {
  job.state = 'running';
  job.error = null;
  const r: Run = { abort: new AbortController(), pausing: false, folders: new Map(), checks: new Map(), ready: new Map(), folderOf: new Map(), copyOf: new Map(), root: '' };
  runs.set(job.id, r);
  save();
  const have = files.get(job.id);
  try {
    r.root = await resolveDest(job, r);
    const todo = job.items.filter((it) => !DONE.includes(it.state));
    for (const it of todo) {
      it.error = null;
      it.state = have?.has(it.rel) ? 'waiting' : 'failed';
      if (!have?.has(it.rel)) it.error = 'This file is not open in this page any more. Upload it again.';
    }
    const runnable = todo.filter((it) => it.state === 'waiting');
    let next = 0;
    let failed = todo.length - runnable.length;
    const lane = async () => {
      while (next < runnable.length) {
        check(r);
        const it = runnable[next++];
        for (let k = next; k < Math.min(runnable.length, next + AHEAD); k++) prepare(job, r, runnable[k]).catch(() => {});
        if (!(await one(job, r, it))) failed++;
      }
    };
    await Promise.all(Array.from({ length: Math.min(PARALLEL, runnable.length) }, lane));
    check(r);
    // Into an album: the files that were there already (skipped, copied) join it too; tus uploads joined it themselves.
    if (job.dest.collection) {
      const ids = job.items.filter((it) => (it.state === 'skipped' || it.state === 'copied' || (it.state === 'done' && !session.info?.uploads?.tus)) && it.entry).map((it) => it.entry!);
      if (ids.length) await api.addItems(job.dest.collection, ids).catch((e) => toast({ kind: 'error', title: 'Some photos did not join the album', message: (e as Error).message }));
    }
    job.state = failed ? 'failed' : 'done';
    job.finished = Date.now();
    const c = countsOf(job);
    if (failed) {
      job.error = failed + (failed === 1 ? ' file' : ' files') + ' failed: ' + (job.items.find((it) => it.state === 'failed')?.error || '');
      toast({ kind: 'error', title: 'Some uploads failed', message: job.error, action: { label: 'Show', run: () => openDrawer() } });
    } else {
      const parts = [c.uploaded + ' uploaded'];
      if (c.skipped) parts.push(c.skipped + ' already there');
      if (c.copied) parts.push(c.copied + ' copied on the server');
      const folder = job.dest.folder;
      const album = job.dest.collection;
      toast({
        title: 'Uploaded ' + job.title,
        message: parts.join(' · ') + ' · ' + job.where,
        action: album ? { label: 'Show', run: () => navigate('/albums/' + encodeURIComponent(album)) } : folder ? { label: 'Show', run: () => navigate('/folders/' + encodeURIComponent(folder)) } : undefined,
      });
    }
  } catch (e) {
    if ((e as Error).name === 'AbortError') {
      job.state = r.pausing ? 'paused' : 'cancelled';
      for (const it of job.items) {
        if (!DONE.includes(it.state)) {
          it.state = job.state === 'paused' ? 'waiting' : 'cancelled';
          it.sent = 0;
        }
      }
      if (job.state === 'cancelled') job.finished = Date.now();
    } else {
      job.state = 'failed';
      job.error = (e as Error).message || String(e);
      job.finished = Date.now();
      for (const it of job.items) {
        if (['hashing', 'checking', 'waiting', 'sending'].includes(it.state)) {
          it.state = 'failed';
          it.error = job.error;
        }
      }
      toast({ kind: 'error', title: 'Upload failed', message: job.error });
    }
  }
  runs.delete(job.id);
  save();
  pump();
}

function openDrawer() {
  void import('../ui.svelte').then((m) => (m.ui.drawer = true));
}

function countsOf(job: Job) {
  const c = { uploaded: 0, skipped: 0, copied: 0 };
  for (const it of job.items) {
    if (it.state === 'done') c.uploaded++;
    else if (it.state === 'skipped') c.skipped++;
    else if (it.state === 'copied') c.copied++;
  }
  return c;
}

/** The folder `dir` ("Retezat/Day 1") below the destination: found by name, else made; once per job. */
function folderFor(r: Run, dir: string): Promise<string> {
  if (!dir) return Promise.resolve(r.root);
  let p = r.folders.get(dir);
  if (!p) {
    p = folderFor(r, dirOf(dir)).then((parent) => findOrMake(parent, baseOf(dir)));
    r.folders.set(dir, p);
    p.catch(() => {
      if (r.folders.get(dir) === p) r.folders.delete(dir);
    });
  }
  return p;
}

function prepare(job: Job, r: Run, it: Item): Promise<Found | null> {
  let p = r.ready.get(it);
  if (!p) {
    p = (async () => {
      const file = files.get(job.id)!.get(it.rel)!;
      if (it.sha256 === undefined || it.sha256 === null) it.sha256 = await sha256Hex(file);
      const folder = await folderFor(r, dirOf(it.rel));
      r.folderOf.set(it, folder);
      return it.sha256 ? existing(job, r, it, folder) : null;
    })();
    r.ready.set(it, p);
  }
  return p;
}

/** Which libraries a duplicate is looked for in: the destination's first, then the others this person reads. */
function lookupLibraries(job: Job): string[] {
  const all = session.libraries.filter((l) => !l.offline).map((l) => l.id);
  const first = job.dest.library;
  return first ? [first, ...all.filter((x) => x !== first)] : all;
}

function existing(job: Job, r: Run, it: Item, folder: string): Promise<Found | null> {
  let batch = r.checks.get(folder);
  if (!batch) {
    batch = { folder, items: [], timer: 0 };
    r.checks.set(folder, batch);
  }
  const b = batch;
  return new Promise((resolve, reject) => {
    b.items.push({ it, resolve, reject });
    const flush = () => {
      if (r.checks.get(folder) === b) r.checks.delete(folder);
      clearTimeout(b.timer);
      lookup(job, b.items.map((x) => x.it), folder).then(
        (found) => b.items.forEach((x, i) => x.resolve(found[i])),
        (e) => b.items.forEach((x) => x.reject(e)),
      );
    };
    if (b.items.length >= CHECK_BATCH) flush();
    else if (!b.timer) b.timer = window.setTimeout(flush, CHECK_MS);
  });
}

async function lookup(job: Job, items: Item[], folder: string): Promise<(Found | null)[]> {
  const libs = lookupLibraries(job);
  const limit = session.info?.limits?.batch || 100;
  const reqs: { i: number; path: string }[] = [];
  items.forEach((it, i) => {
    for (const l of libs) reqs.push({ i, path: '/v1/entries?library=' + encodeURIComponent(l) + '&sha256=' + it.sha256 + '&size=' + it.size });
  });
  const hits: Entry[][] = items.map(() => []);
  for (let k = 0; k < reqs.length; k += limit) {
    const part = reqs.slice(k, k + limit);
    const res = await api.batch(part.map((q) => ({ method: 'GET', path: q.path })));
    (res.responses || []).forEach((x, j) => {
      if (x.status === 200 && x.body?.items) hits[part[j].i].push(...(x.body.items as Entry[]).filter((e) => !e.trashed));
    });
  }
  return hits.map((list) => {
    const here = list.find((e) => e.parent === folder);
    if (here) return { where: 'here', name: here.name, entry: here };
    if (list[0]) return { where: 'elsewhere', name: list[0].name, entry: list[0] };
    return null;
  });
}

/** One file, start to end: true when it is there (uploaded, already there, or copied). */
async function one(job: Job, r: Run, it: Item): Promise<boolean> {
  let found: Found | null;
  try {
    if (!it.sha256 && !r.ready.has(it)) it.state = 'hashing';
    found = await prepare(job, r, it);
  } catch (e) {
    if ((e as Error).name === 'AbortError') throw e;
    it.state = 'failed';
    it.error = (e as Error).message || String(e);
    return false;
  }
  check(r);
  if (found && found.where === 'here') {
    it.state = 'skipped';
    it.result = found.name;
    it.entry = found.entry.id;
    save();
    return true;
  }
  r.copyOf.set(it, found && found.where === 'elsewhere' ? found.entry : null);
  return send(job, r, it);
}

async function send(job: Job, r: Run, it: Item): Promise<boolean> {
  const folder = r.folderOf.get(it) || r.root;
  const file = files.get(job.id)!.get(it.rel)!;
  for (let attempt = 0; attempt <= RETRIES; attempt++) {
    if (r.abort.signal.aborted) return false;
    try {
      it.state = 'sending';
      it.sent = 0;
      const src = r.copyOf.get(it);
      if (src) {
        try {
          const e = await api.copy(folder, src.id);
          it.state = 'copied';
          it.result = e.name;
          it.entry = e.id;
          save();
          return true;
        } catch (e) {
          // Gone from its disk since it was indexed: the bytes go up after all.
          if (!(e instanceof ApiError) || (e.status !== 404 && e.status !== 403)) throw e;
          r.copyOf.set(it, null);
        }
      }
      const res = await put(folder, file, it, r, job.dest.collection || null);
      it.state = res.created ? 'done' : 'skipped';
      it.result = res.name;
      it.entry = res.id || null;
      it.error = null;
      save();
      return true;
    } catch (e) {
      if ((e as Error).name === 'AbortError') throw e;
      it.error = (e as Error).message || String(e);
      const status = (e as ApiError).status;
      if (attempt === RETRIES || (status && status >= 400 && status < 500 && status !== 408 && status !== 409 && status !== 423 && status !== 429)) {
        it.state = 'failed';
        return false;
      }
      await new Promise((res) => setTimeout(res, 1000 * Math.pow(4, attempt)));
    }
  }
  return false;
}

/** Bytes up: tus when the server has it (GET /v1 `uploads.tus`), else one PUT. */
type Stored = { name: string; created: boolean; id?: string };

function put(folder: string, file: File, it: Item, r: Run, collection: string | null): Promise<Stored> {
  const endpoint = session.info?.uploads?.tus;
  return endpoint ? tusUpload(endpoint, folder, file, it, r, collection) : plainPut(folder, file, it, r);
}

function tusUpload(endpoint: string, folder: string, file: File, it: Item, r: Run, collection: string | null): Promise<Stored> {
  return new Promise((resolve, reject) => {
    let outcome: Stored | null = null;
    let settled = false;
    let lastMove = Date.now();
    let allSent = false;
    let watchdog = 0;
    const finish = (fn: () => void) => {
      if (settled) return;
      settled = true;
      clearInterval(watchdog);
      r.abort.signal.removeEventListener('abort', cancel);
      fn();
    };
    const upload = new tus.Upload(file, {
      endpoint,
      headers: { 'X-Wirephoto': '1' },
      // Into an album: the server adds the stored file to it, even after a restart (proposal 6.12).
      metadata: { parent: folder, filename: it.name, ...(it.sha256 ? { sha256: it.sha256 } : {}), ...(collection ? { collection } : {}) },
      uploadDataDuringCreation: file.size <= CREATE_WITH_DATA_MAX,
      retryDelays: [0, 1000, 3000, 5000, 10000],
      removeFingerprintOnSuccess: true,
      // The same file into the same folder (the default would also match another folder).
      fingerprint: (f) => Promise.resolve(['wp-tus', location.host, folder, it.name, (f as File).size, (f as File).lastModified || 0].join('|')),
      onProgress: (sent, total) => {
        lastMove = Date.now();
        allSent = total > 0 && sent >= total;
        tick(sent - it.sent);
        it.sent = sent;
      },
      onAfterResponse: (_req, res) => {
        lastMove = Date.now();
        const id = res.getHeader('Wirephoto-Entry');
        if (id) {
          const nm = res.getHeader('Wirephoto-Entry-Name');
          outcome = { id, name: nm ? decodeURIComponent(nm) : it.name, created: res.getHeader('Wirephoto-Stored') !== 'existed' };
        }
      },
      onSuccess: () => {
        if (outcome) return finish(() => resolve(outcome!));
        // Complete, but the answer that said what was stored did not reach the page: the server keeps it an hour.
        const path = new URL(upload.url || '', location.href).pathname;
        get<{ entry?: Entry; created?: boolean }>(path)
          .then((b) => finish(() => resolve({ id: b?.entry?.id, name: b?.entry?.name || it.name, created: !!b?.created })))
          .catch((e) => finish(() => reject(e)));
      },
      onError: (err) => finish(() => reject(tusError(err))),
    });
    const cancel = () => {
      void upload.abort(false);
      finish(() => reject(new Cancelled('Cancelled')));
    };
    if (r.abort.signal.aborted) return reject(new Cancelled('Cancelled'));
    r.abort.signal.addEventListener('abort', cancel, { once: true });
    // Nothing moving while the bytes go up, or no answer after the last of them: drop the request and go on from
    // what the server has (tus asks with HEAD on the next start). Said in the drawer: "retried after a stall".
    watchdog = window.setInterval(() => {
      if (settled || Date.now() - lastMove < (allSent ? TUS_ANSWER_MS : STALL_SENDING_MS)) return;
      lastMove = Date.now();
      allSent = false;
      it.stalls = (it.stalls || 0) + 1;
      void upload.abort(false).then(() => {
        if (!settled) upload.start();
      });
    }, 1000);
    upload.findPreviousUploads().then(
      (prev) => {
        if (prev.length) upload.resumeFromPreviousUpload(prev[0]);
        upload.start();
      },
      () => upload.start(),
    );
  });
}

function tusError(err: Error & { originalResponse?: tus.HttpResponse | null }): Error {
  const res = err.originalResponse;
  if (!res) return new ApiError(0, 'The server cannot be reached: ' + (err.message || 'no answer'));
  let body: { detail?: string; title?: string; code?: string } | null = null;
  try {
    body = JSON.parse(res.getBody() || 'null');
  } catch {
    /* not JSON */
  }
  return new ApiError(res.getStatus(), body?.detail || body?.title || 'The server answered ' + res.getStatus(), body?.code);
}

const hexToBase64 = (hex: string) => btoa(String.fromCharCode(...(hex.match(/../g) || []).map((h) => parseInt(h, 16))));

function plainPut(folder: string, file: File, it: Item, r: Run): Promise<Stored> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('PUT', '/v1/entries/' + encodeURIComponent(folder) + '/children/' + encodeURIComponent(it.name));
    xhr.setRequestHeader('X-Wirephoto', '1');
    xhr.setRequestHeader('Content-Type', file.type || 'application/octet-stream');
    if (it.sha256) xhr.setRequestHeader('Content-Digest', 'sha-256=:' + hexToBase64(it.sha256) + ':');
    xhr.upload.onprogress = (e) => {
      tick(e.loaded - it.sent);
      it.sent = e.loaded;
    };
    const abort = () => xhr.abort();
    r.abort.signal.addEventListener('abort', abort, { once: true });
    xhr.onload = () => {
      r.abort.signal.removeEventListener('abort', abort);
      let body: (Entry & { detail?: string; code?: string }) | null = null;
      try {
        body = xhr.responseText ? JSON.parse(xhr.responseText) : null;
      } catch {
        /* not JSON */
      }
      if (xhr.status >= 200 && xhr.status < 300) resolve({ id: body?.id, name: body?.name || it.name, created: xhr.status === 201 });
      else reject(new ApiError(xhr.status, body?.detail || 'The server answered ' + xhr.status, body?.code));
    };
    xhr.onerror = () => reject(new ApiError(0, 'The connection to the server failed'));
    xhr.onabort = () => reject(new Cancelled('Cancelled'));
    xhr.send(file);
  });
}

// ---- the drawer's buttons -----------------------------------------------------------------------------------

export function pause(job: Job) {
  const r = runs.get(job.id);
  if (job.state === 'running' && r) {
    r.pausing = true;
    r.abort.abort();
  } else if (job.state === 'waiting') {
    job.state = 'paused';
    save();
  }
}

export function cancel(job: Job) {
  const r = runs.get(job.id);
  if (job.state === 'running' && r) {
    r.abort.abort();
    return;
  }
  if (['waiting', 'paused', 'interrupted'].includes(job.state)) {
    job.state = 'cancelled';
    job.finished = Date.now();
    save();
  }
}

/** Go on with a paused, failed or interrupted job: failed files are tried again, what is done stays done. */
export function resume(job: Job) {
  const have = files.get(job.id);
  for (const it of job.items) {
    if ((it.state === 'failed' || it.state === 'cancelled' || it.state === 'waiting') && have?.has(it.rel)) {
      it.state = 'waiting';
      it.error = null;
    } else if (!DONE.includes(it.state) && !have?.has(it.rel)) {
      it.state = 'failed';
      it.error = 'This page cannot read it again after a reload. Upload it again: what already arrived is not sent twice.';
    }
  }
  job.finished = null;
  job.seen = false;
  job.state = job.items.some((it) => it.state === 'waiting') ? 'waiting' : 'failed';
  save();
  pump();
}

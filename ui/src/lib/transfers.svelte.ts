// Uploads on screen (lith's transfers.js and transfer-drawer.js): the jobs, their files and their states, kept for 30
// days. The engine that sends them (upload/engine.ts, with tus-js-client) is loaded with the first upload.

import type { Picked } from './upload/files';

export type ItemState = 'waiting' | 'hashing' | 'checking' | 'sending' | 'done' | 'skipped' | 'copied' | 'failed' | 'cancelled';
export type JobState = 'waiting' | 'running' | 'paused' | 'interrupted' | 'failed' | 'done' | 'cancelled';

export interface Item {
  rel: string;
  name: string;
  size: number;
  mtime: number;
  state: ItemState;
  sent: number;
  error?: string | null;
  /** The name it was stored under, when not its own (a taken name gets the next free one). */
  result?: string | null;
  stalls?: number;
  sha256?: string | null;
  /** The entry it became (or already was). */
  entry?: string | null;
}

/** Where a job goes: a folder, and how it is said ("Photos › Uploads › 2026-11-19"). */
export interface Dest {
  /** The folder's entry ID; null until the default target is decided (made when the job starts). */
  folder: string | null;
  library: string | null;
  where: string;
  /** For the default target: the folder path to find or make under the library's root. */
  makePath?: string[];
  /** Into an album: its ID (the tus metadata `collection`; files already there are added to it). */
  collection?: string | null;
}

export interface Job {
  id: string;
  created: number;
  state: JobState;
  title: string;
  where: string;
  dest: Dest;
  items: Item[];
  error?: string | null;
  finished?: number | null;
  seen?: boolean;
}

export const DONE: ItemState[] = ['done', 'skipped', 'copied'];
export const LIVE: JobState[] = ['running', 'waiting', 'paused', 'interrupted', 'failed'];

export const transfers = $state<{ jobs: Job[]; rate: number }>({ jobs: [], rate: 0 });

/** Files by job and item, outside the reactive state (a File is not data to watch). */
export const files = new Map<string, Map<string, File>>();

const KEY = 'wirephoto.transfers';
const KEEP_DAYS = 30;
const KEEP_JOBS = 100;

export function summary() {
  const live = transfers.jobs.filter((j) => j.state === 'running' || j.state === 'waiting');
  let bytesTotal = 0;
  let bytesSent = 0;
  let count = 0;
  let filesDone = 0;
  for (const j of live) {
    for (const it of j.items) {
      bytesTotal += it.size || 0;
      bytesSent += DONE.includes(it.state) ? it.size || 0 : it.sent || 0;
      count++;
      if (DONE.includes(it.state)) filesDone++;
    }
  }
  return {
    running: live.length,
    failed: transfers.jobs.filter((j) => j.state === 'failed' && !j.seen).length,
    interrupted: transfers.jobs.filter((j) => j.state === 'interrupted').length,
    bytesTotal,
    bytesSent,
    files: count,
    filesDone,
    job: live[live.length - 1] || null,
    rate: transfers.rate,
  };
}

export function counts(job: Job) {
  const c = { uploaded: 0, skipped: 0, copied: 0, failed: 0 };
  for (const it of job.items) {
    if (it.state === 'done') c.uploaded++;
    else if (it.state === 'skipped') c.skipped++;
    else if (it.state === 'copied') c.copied++;
    else if (it.state === 'failed') c.failed++;
  }
  return c;
}

export function jobBytes(job: Job) {
  let total = 0;
  let sent = 0;
  for (const it of job.items) {
    total += it.size || 0;
    sent += DONE.includes(it.state) ? it.size || 0 : it.sent || 0;
  }
  return { total, sent };
}

// ---- kept between visits: the jobs without their files (a File cannot outlive the page) ----------------------

let saveTimer = 0;
export function save() {
  clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => {
    const keep = transfers.jobs.slice(0, KEEP_JOBS).map((j) => ({
      ...j,
      items: j.items.map((it) => ({ rel: it.rel, name: it.name, size: it.size, mtime: it.mtime, state: it.state, sent: 0, error: it.error, result: it.result, stalls: it.stalls, sha256: it.sha256 })),
    }));
    try {
      localStorage.setItem(KEY, JSON.stringify(keep));
    } catch {
      // Over the quota: the oldest go first.
      try {
        localStorage.setItem(KEY, JSON.stringify(keep.slice(0, 20)));
      } catch {
        /* none kept */
      }
    }
  }, 300);
}

let restored = false;
export function restoreTransfers() {
  if (restored) return;
  restored = true;
  let list: Job[] = [];
  try {
    list = JSON.parse(localStorage.getItem(KEY) || '[]');
  } catch {
    list = [];
  }
  const cutoff = Date.now() - KEEP_DAYS * 864e5;
  transfers.jobs = list
    .filter((j) => j && j.id && !(j.finished && j.finished < cutoff))
    .map((j) => {
      // A job the last page left running: it waits for the person to upload those files again.
      if (j.state === 'running' || j.state === 'waiting') j.state = 'interrupted';
      for (const it of j.items) {
        if (['hashing', 'sending', 'checking'].includes(it.state)) it.state = 'waiting';
        it.sent = 0;
      }
      return j;
    });
}

// ---- the actions (the engine does the work) -----------------------------------------------------------------

const engine = () => import('./upload/engine');

/** A new job: `picked` files into `dest`. Starts at once (one job at a time, oldest first). */
export async function upload(picked: Picked[], dest: Dest, title?: string): Promise<Job> {
  const e = await engine();
  return e.add(picked, dest, title);
}

export async function pause(job: Job) {
  (await engine()).pause(job);
}
export async function cancel(job: Job) {
  (await engine()).cancel(job);
}
export async function resume(job: Job) {
  (await engine()).resume(job);
}

/** Forget a finished job. */
export function remove(job: Job) {
  if (job.state === 'running') return;
  transfers.jobs = transfers.jobs.filter((j) => j.id !== job.id);
  files.delete(job.id);
  save();
}

export function clearHistory() {
  transfers.jobs = transfers.jobs.filter((j) => !['done', 'cancelled'].includes(j.state));
  save();
}

/** The failures have been looked at: the toolbar stops pointing at them. */
export function markSeen() {
  let any = false;
  for (const j of transfers.jobs) {
    if (j.state === 'failed' && !j.seen) {
      j.seen = true;
      any = true;
    }
  }
  if (any) save();
}

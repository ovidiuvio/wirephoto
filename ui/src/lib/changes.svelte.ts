// The shell's one changes stream (docs/proposal-ui.md 1.2): GET /v1/changes as Server-Sent Events, read with fetch
// (EventSource cannot be aborted cleanly or told what to resume from), reconnecting with Last-Event-ID.

import type { Entry } from './api';

export interface Change {
  seq: number;
  type: 'created' | 'updated' | 'deleted';
  entry: Entry;
  /** `collections` or `annotations` (topics=): then `object` is what changed, and `entry` is null. */
  topic?: string;
  object?: any;
}

export const live = $state<{ connected: boolean; since: number | null }>({ connected: false, since: null });

type Listener = (c: Change) => void;
const listeners = new Set<Listener>();
let ctl: AbortController | null = null;
let lastId: string | null = null;
let retry = 1000;
let failures = 0;
let coalesce = true;
// Albums and annotations as they change (another tab, lithmakase, a member): asked for, dropped if refused.
let topics = true;

export function onChange(fn: Listener) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/** An album, set or smart album changed (its card), or left (`{id, trashed: true}`). */
const colListeners = new Set<(c: any) => void>();
export function onCollection(fn: (c: any) => void) {
  colListeners.add(fn);
  return () => colListeners.delete(fn);
}

/** An entry's annotations changed: `{entry, rating, flag, label, keywords, favourite, …}`. */
const annListeners = new Set<(a: any) => void>();
export function onAnnotation(fn: (a: any) => void) {
  annListeners.add(fn);
  return () => annListeners.delete(fn);
}

/** Folders whose entries changed (a `filled` event): what is on screen from them is read again. */
const fillListeners = new Set<(parents: string[]) => void>();
export function onFilled(fn: (parents: string[]) => void) {
  fillListeners.add(fn);
  return () => fillListeners.delete(fn);
}

export function startChanges() {
  if (ctl) return;
  ctl = new AbortController();
  void run(ctl.signal);
}

export function stopChanges() {
  ctl?.abort();
  ctl = null;
  live.connected = false;
}

async function run(signal: AbortSignal) {
  while (!signal.aborted) {
    try {
      const headers: Record<string, string> = { Accept: 'text/event-stream' };
      if (lastId) headers['Last-Event-ID'] = lastId;
      const q = [coalesce ? 'coalesce=true' : '', topics ? 'topics=entries,collections,annotations' : ''].filter(Boolean).join('&');
      const res = await fetch('/v1/changes' + (q ? '?' + q : ''), { headers, credentials: 'same-origin', cache: 'no-store', signal });
      // A server without these options refuses them: ask without them, the newest first.
      if (res.status === 400 && (topics || coalesce)) {
        if (topics) topics = false;
        else coalesce = false;
        continue;
      }
      if (res.status === 401) {
        live.connected = false;
        return;
      }
      if (res.status === 410) lastId = null;
      if (!res.ok || !res.body) throw new Error('changes: ' + res.status);
      live.connected = true;
      retry = 1000;
      failures = 0;
      await read(res.body, signal);
    } catch (e) {
      if (signal.aborted) break;
    }
    live.connected = false;
    if (signal.aborted) break;
    // A restart takes a second or two: try every second for a while, then back off.
    await new Promise((r) => setTimeout(r, retry));
    failures++;
    retry = failures < 15 ? 1000 : Math.min(30000, retry * 2);
  }
}

async function read(body: ReadableStream<Uint8Array>, signal: AbortSignal) {
  const reader = body.getReader();
  const dec = new TextDecoder();
  let buf = '';
  signal.addEventListener('abort', () => reader.cancel().catch(() => {}), { once: true });
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return;
    buf += dec.decode(value, { stream: true });
    let i: number;
    while ((i = buf.search(/\r?\n\r?\n/)) >= 0) {
      const block = buf.slice(0, i);
      buf = buf.slice(i).replace(/^\r?\n\r?\n/, '');
      dispatch(block);
    }
  }
}

function dispatch(block: string) {
  let id: string | null = null;
  let event = 'message';
  const data: string[] = [];
  for (const line of block.split(/\r?\n/)) {
    if (!line || line.startsWith(':')) continue;
    const c = line.indexOf(':');
    const field = c < 0 ? line : line.slice(0, c);
    const value = c < 0 ? '' : line.slice(c + 1).replace(/^ /, '');
    if (field === 'id') id = value;
    else if (field === 'event') event = value;
    else if (field === 'data') data.push(value);
  }
  if (id) lastId = id;
  if (!data.length) return;
  if (event === 'filled') {
    // Updates gathered (coalesce=true): indexing, renames, trash and restore, by the folders they are in.
    try {
      const f = JSON.parse(data.join('\n'));
      const parents: string[] = Array.isArray(f.parents) ? f.parents : [];
      fillListeners.forEach((fn) => fn(parents));
    } catch {
      /* not one */
    }
    return;
  }
  if (event !== 'change' && event !== 'message') return;
  try {
    const parsed = JSON.parse(data.join('\n'));
    const list: Change[] = Array.isArray(parsed) ? parsed : Array.isArray(parsed.changes) ? parsed.changes : [parsed];
    for (const c of list) {
      if (c?.topic === 'collections' && c.object) {
        live.since = c.seq ?? live.since;
        colListeners.forEach((fn) => fn(c.object));
        continue;
      }
      if (c?.topic === 'annotations' && c.object) {
        live.since = c.seq ?? live.since;
        annListeners.forEach((fn) => fn(c.object));
        continue;
      }
      if (!c || !c.entry) continue;
      live.since = c.seq ?? live.since;
      listeners.forEach((fn) => fn(c));
    }
  } catch {
    /* not a change */
  }
}

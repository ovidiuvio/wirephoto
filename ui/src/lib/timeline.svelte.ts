// The timeline's data (docs/proposal-ui.md 1.3, 3.2). Two ways to fill it:
//
//   index  GET /v1/timeline gives every day's count and mean shape at once, so the whole scroll is known; a day's
//          photos are read when it comes near the screen (`takenOn`).
//   list   a server without the timeline index (404): the photos listed newest first, page by page, per library or
//          folder, merged; more are read as the scroll nears the end.

import { api, isMissing, type Entry } from './api';
import { INCLUDE } from './organise.svelte';
import { dayLabel, dayOf, n } from './format';
import type { GridGroup } from '../components/PhotoGrid.svelte';

export type Source = { type: 'all' } | { type: 'library'; id: string } | { type: 'folder'; id: string } | { type: 'scope'; id: 'mine' | 'shared' };

/** Annotation filters (6.3): rating (">=4"), flag, label, keyword, favourite, and a query (q). */
export type Filters = Record<string, string>;

export const KINDS = 'image,raw,video';

interface Day {
  key: string;
  count: number;
  aspect: number;
  items: Entry[] | null;
}

const takenMs = (e: Entry) => {
  const t = e.media?.taken ? Date.parse(e.media.taken) : NaN;
  return isNaN(t) ? null : t;
};
const keyOf = (e: Entry) => (e.media?.taken ? dayOf(e.media.taken) || 'undated' : 'undated');
const byTakenDesc = (a: Entry, b: Entry) => (takenMs(b) ?? 0) - (takenMs(a) ?? 0) || a.name.localeCompare(b.name);
const isPhoto = (e: Entry) => e.kind === 'image' || e.kind === 'raw' || e.kind === 'video';

function aspectOf(items: Entry[]): number {
  let s = 0;
  let k = 0;
  for (const e of items) {
    if (e.media?.width && e.media.height) {
      s += e.media.width / e.media.height;
      k++;
    }
  }
  return k ? s / k : 1.5;
}

interface Cursor {
  src: Source;
  next?: string;
  done: boolean;
  /** The capture time of the last photo read from this source: nothing newer can still come from it. */
  last: number | null;
}

export class TimelineModel {
  mode = $state<'index' | 'list' | null>(null);
  days = $state<Day[]>([]);
  loading = $state(true);
  more = $state(false);
  error = $state<string | null>(null);
  /** list mode: every source read to its end. */
  exhausted = $state(false);
  undated = $state(0);
  total = $state(0);

  private sources: Source[];
  private listSources: Source[];
  private filters: Filters;
  private pending = new Set<string>();
  private cursors: Cursor[] = [];
  private held: Entry[] = [];
  private seen = new Set<string>();
  private alive = true;

  /** `sources` for the index; `listSources` for the fallback ("everything" is each library there). */
  constructor(sources: Source[], listSources: Source[], filters: Filters = {}) {
    this.sources = sources;
    this.listSources = listSources;
    this.filters = filters;
  }

  private get filtered() {
    return Object.keys(this.filters).length > 0;
  }

  destroy() {
    this.alive = false;
  }

  get groups(): GridGroup[] {
    return this.days.map((d) => ({
      key: d.key,
      label: d.key === 'undated' ? 'No date' : dayLabel(d.key),
      meta: d.count === 1 ? '1 photo' : n(d.count) + ' photos',
      count: d.count,
      aspect: d.aspect,
      items: d.items,
    }));
  }

  async start() {
    this.loading = true;
    this.error = null;
    try {
      // The index knows counts, not ratings: a filtered timeline is listed.
      if (this.filtered) throw Object.assign(new Error('filtered'), { status: 404 });
      const parts = await Promise.all(this.sources.map((s) => api.timeline(scopeOf(s))));
      if (!this.alive) return;
      const byDay = new Map<string, { count: number; asum: number }>();
      let undated = 0;
      for (const t of parts) {
        undated += t.undated || 0;
        for (const b of t.buckets || []) {
          const d = byDay.get(b.day) || { count: 0, asum: 0 };
          d.count += b.count;
          d.asum += (b.aspect || 1.5) * b.count;
          byDay.set(b.day, d);
        }
      }
      this.mode = 'index';
      this.undated = undated;
      this.days = [...byDay.entries()]
        .sort((a, b) => (a[0] < b[0] ? 1 : -1))
        .map(([key, d]) => ({ key, count: d.count, aspect: d.count ? d.asum / d.count : 1.5, items: null as Entry[] | null }));
      // Photos with no capture time, last (takenOn=none).
      if (undated) this.days.push({ key: 'undated', count: undated, aspect: 1.5, items: null });
      this.total = this.days.reduce((s, d) => s + d.count, 0) + undated;
      this.exhausted = true;
    } catch (e) {
      if (!this.alive) return;
      if (!isMissing(e) && (e as { status?: number }).status !== 404) {
        this.error = (e as Error).message;
        this.loading = false;
        return;
      }
      this.mode = 'list';
      this.cursors = this.listSources.map((src) => ({ src, done: false, last: null }));
      await this.loadMore();
    }
    this.loading = false;
  }

  /** index mode: the photos of one day. */
  async need(key: string) {
    if (this.mode !== 'index' || this.pending.has(key)) return;
    const day = this.days.find((d) => d.key === key);
    if (!day || day.items) return;
    this.pending.add(key);
    try {
      const lists = await Promise.all(
        this.listSources.map((s) => api.entriesAll({ ...dayParams(s), takenOn: key === 'undated' ? 'none' : key, kind: KINDS, sort: '-taken', include: INCLUDE })),
      );
      if (!this.alive) return;
      const items = dedupe(lists.flat()).filter((e) => !e.trashed).sort(byTakenDesc);
      const d = this.days.find((x) => x.key === key);
      if (d) {
        d.items = items;
        d.count = items.length;
        d.aspect = aspectOf(items);
      }
    } catch (e) {
      // A server that cannot list the undated group yet: it is counted, not shown.
      if (key === 'undated') this.days = this.days.filter((d) => d.key !== 'undated');
      else this.error = (e as Error).message;
    } finally {
      this.pending.delete(key);
    }
  }

  /** list mode: the next pages, until what is shown reaches past the screen. */
  async loadMore() {
    if (this.mode !== 'list' || this.more || this.exhausted) return;
    this.more = true;
    try {
      for (let round = 0; round < 20 && !this.exhausted; round++) {
      // Read from the sources holding the frontier back (whose last photo is the newest, or that have not been read),
      // so what is shown can grow in the right order.
      const open = this.cursors.filter((c) => !c.done);
      const frontier = Math.max(...open.map((x) => x.last ?? Infinity));
      const behind = open.filter((c) => c.last === null || c.last === frontier);
      const take = behind.length ? behind : open;
      const pages = await Promise.all(
        take.map((c) => api.entries({ ...listParams(c.src), ...this.filters, kind: KINDS, sort: '-taken', limit: 500, cursor: c.next, include: INCLUDE })),
      );
      if (!this.alive) return;
      pages.forEach((p, i) => {
        const c = take[i];
        c.next = p.next;
        c.done = !p.next;
        for (const e of p.items) {
          if (e.trashed || this.seen.has(e.id)) continue;
          this.seen.add(e.id);
          this.held.push(e);
          const t = takenMs(e);
          if (t !== null) c.last = c.last === null ? t : Math.min(c.last, t);
        }
      });
      if (this.release() > 0) break;
      }
    } catch (e) {
      this.error = (e as Error).message;
      this.exhausted = true;
    } finally {
      this.more = false;
    }
  }

  // Photos newer than every open source's last one are in their final order: shown. The rest wait.
  private release(): number {
    const open = this.cursors.filter((c) => !c.done);
    const frontier = open.length ? Math.max(...open.map((c) => c.last ?? Infinity)) : -Infinity;
    const ready: Entry[] = [];
    const wait: Entry[] = [];
    for (const e of this.held) {
      const t = takenMs(e);
      if (!open.length || (t !== null && t >= frontier)) ready.push(e);
      else wait.push(e);
    }
    this.held = wait;
    if (!open.length) this.exhausted = true;
    if (ready.length) this.addEntries(ready);
    return ready.length;
  }

  private addEntries(list: Entry[]) {
    const byKey = new Map(this.days.map((d) => [d.key, d]));
    const touched = new Set<string>();
    for (const e of list) {
      const k = keyOf(e);
      let d = byKey.get(k);
      if (!d) {
        d = { key: k, count: 0, aspect: 1.5, items: [] };
        byKey.set(k, d);
      }
      (d.items ||= []).push(e);
      touched.add(k);
    }
    for (const k of touched) {
      const d = byKey.get(k)!;
      d.items = [...(d.items || [])].sort(byTakenDesc);
      d.count = d.items.length;
      d.aspect = aspectOf(d.items);
    }
    this.days = sortDays([...byKey.values()]);
    this.total = this.days.reduce((s, d) => s + d.count, 0);
  }

  /** A photo from the changes stream: placed in its day if the day is loaded, else counted. */
  apply(e: Entry, type: 'created' | 'updated' | 'deleted') {
    const gone = type === 'deleted' || e.trashed;
    let changed = false;
    for (const d of this.days) {
      if (!d.items) continue;
      const i = d.items.findIndex((x) => x.id === e.id);
      if (i >= 0) {
        if (gone || keyOf(e) !== d.key) {
          d.items = d.items.filter((x) => x.id !== e.id);
          d.count = d.items.length;
        } else {
          // What the listing carried and a change does not (annotations, album count) is kept.
          d.items = d.items.map((x) => (x.id === e.id ? { ...e, annotations: e.annotations ?? x.annotations, albums: e.albums ?? x.albums } : x));
          return;
        }
        changed = true;
      }
    }
    if (!gone && isPhoto(e)) {
      const k = keyOf(e);
      const d = this.days.find((x) => x.key === k);
      if (d) {
        if (d.items) {
          d.items = [...d.items, e].sort(byTakenDesc);
          d.count = d.items.length;
        } else d.count++;
      } else if (this.mode === 'list' && !this.exhausted && k !== 'undated' && this.days.length && k < this.days[this.days.length - 1].key) {
        // Older than what is shown: it comes with its page.
      } else {
        this.days = sortDays([...this.days, { key: k, count: 1, aspect: aspectOf([e]), items: [e] }]);
      }
      this.seen.add(e.id);
      changed = true;
    }
    if (changed) {
      this.days = this.days.filter((d) => d.count > 0 || !d.items);
      this.total = this.days.reduce((s, d) => s + d.count, 0);
    }
  }

  /**
   * A photo seen in a folder listing that the grid does not show: placed if its day is loaded (or new). A day only
   * counted, not loaded, already counts it.
   */
  addIfNew(e: Entry) {
    if (!isPhoto(e) || e.trashed) return;
    const d = this.days.find((x) => x.key === keyOf(e));
    if (d && !d.items) return;
    if (d?.items?.some((x) => x.id === e.id)) return;
    this.apply(e, 'created');
  }

  /** Photos trashed from here: out of the grid at once. */
  remove(ids: Set<string>) {
    for (const d of this.days) {
      if (!d.items) continue;
      const left = d.items.filter((x) => !ids.has(x.id));
      if (left.length !== d.items.length) {
        d.items = left;
        d.count = left.length;
      }
    }
    this.days = this.days.filter((d) => d.count > 0);
    this.total = this.days.reduce((s, d) => s + d.count, 0);
  }

  /** Loaded days read again (a `filled` event for a folder on screen, an undo). */
  async reload(keys?: string[]) {
    if (this.mode === 'index') {
      for (const d of this.days) if (!keys || keys.includes(d.key)) d.items = null;
      this.days = [...this.days];
    }
  }
}

function sortDays(days: Day[]): Day[] {
  return days.sort((a, b) => (a.key === 'undated' ? 1 : b.key === 'undated' ? -1 : a.key < b.key ? 1 : a.key > b.key ? -1 : 0));
}

function dedupe(list: Entry[]): Entry[] {
  const seen = new Set<string>();
  return list.filter((e) => (seen.has(e.id) ? false : (seen.add(e.id), true)));
}

function scopeOf(s: Source): string {
  return s.type === 'all' ? 'all' : s.type === 'scope' ? s.id : s.type + ':' + s.id;
}

function dayParams(s: Source): Record<string, string | boolean> {
  if (s.type === 'all' || s.type === 'scope') return { all: true };
  if (s.type === 'library') return { library: s.id };
  return { parent: s.id, recursive: true };
}

function listParams(s: Source): Record<string, string | boolean> {
  if (s.type === 'scope') return { all: true };
  if (s.type === 'library') return { library: s.id };
  if (s.type === 'folder') return { parent: s.id, recursive: true };
  return { all: true };
}

/** Photos already listed, grouped by their day (newest first; undated last), for a grid of search results. */
export function groupDays(list: Entry[]): GridGroup[] {
  const byKey = new Map<string, Entry[]>();
  for (const e of list) {
    const k = keyOf(e);
    if (!byKey.has(k)) byKey.set(k, []);
    byKey.get(k)!.push(e);
  }
  return [...byKey.entries()]
    .sort((a, b) => (a[0] === 'undated' ? 1 : b[0] === 'undated' ? -1 : a[0] < b[0] ? 1 : a[0] > b[0] ? -1 : 0))
    .map(([key, items]) => ({ key, label: key === 'undated' ? 'No date' : dayLabel(key), meta: items.length === 1 ? '1 photo' : n(items.length) + ' photos', count: items.length, aspect: aspectOf(items), items }));
}

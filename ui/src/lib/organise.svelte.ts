// Saying things about photos (docs/proposal-ui.md 1.3, 1.4; proposal 6.3): rating, flag, colour label, keywords and
// favourite, for one photo or a selection. The change shows at once on the entries on screen (they are reactive),
// the server confirms it, and a toast says what happened with an Undo.

import { api, type AnnotationSet, type Annotations, type Entry } from './api';
import { plural } from './format';
import { fail, toast } from './toast.svelte';

export const LABELS = [
  { id: 'red', name: 'Red', key: '6', color: '#ff5a52' },
  { id: 'yellow', name: 'Yellow', key: '7', color: '#f5c84c' },
  { id: 'green', name: 'Green', key: '8', color: '#56c271' },
  { id: 'blue', name: 'Blue', key: '9', color: '#4d9fff' },
  { id: 'purple', name: 'Purple', key: '', color: '#b07cf0' },
] as const;

export const labelColor = (l: string | null | undefined) => LABELS.find((x) => x.id === (l || '').toLowerCase())?.color || (l ? '#98989d' : '');

export const INCLUDE = 'annotations,albums';

const empty = (): Annotations => ({ rating: 0, flag: 0, label: null, keywords: [], favourite: false, etag: '' });

/** The annotations of an entry, made if it has none yet (an entry listed without include). */
export function annOf(e: Entry): Annotations {
  if (!e.annotations) e.annotations = empty();
  return e.annotations;
}

const MAX_IDS = 1000;

async function send(ids: string[], set: AnnotationSet) {
  if (ids.length === 1) {
    await api.annotate(ids[0], set);
    return;
  }
  for (let i = 0; i < ids.length; i += MAX_IDS) await api.annotateMany(ids.slice(i, i + MAX_IDS), set);
}

function describe(set: AnnotationSet): string {
  if (set.rating !== undefined) return set.rating ? 'Rated ' + '★'.repeat(set.rating) : 'Rating cleared';
  if (set.flag !== undefined) return set.flag === 1 ? 'Picked' : set.flag === -1 ? 'Rejected' : 'Flag cleared';
  if (set.label !== undefined) return set.label ? 'Labelled ' + (LABELS.find((l) => l.id === set.label)?.name || set.label) : 'Label cleared';
  if (set.favourite !== undefined) return set.favourite ? 'Added to favourites' : 'Removed from favourites';
  return 'Keywords changed';
}

type Field = 'rating' | 'flag' | 'label' | 'favourite';

/**
 * Sets one field on `list`, at once on screen, then on the server. Undo puts back what each had: one request per
 * previous value, so a selection with mixed ratings comes back as it was.
 */
export async function annotate(list: Entry[], set: AnnotationSet, opts: { quiet?: boolean } = {}) {
  const editable = list.filter((e) => e.kind !== 'folder');
  if (!editable.length) return;
  const field = Object.keys(set)[0] as Field;
  const before = new Map<string, unknown>();
  for (const e of editable) {
    const a = annOf(e);
    before.set(e.id, a[field]);
    (a as unknown as Record<string, unknown>)[field] = (set as Record<string, unknown>)[field];
  }
  try {
    await send(editable.map((e) => e.id), set);
  } catch (err) {
    for (const e of editable) (annOf(e) as unknown as Record<string, unknown>)[field] = before.get(e.id);
    fail('Could not change ' + (editable.length === 1 ? '“' + editable[0].name + '”' : plural(editable.length, 'photo')), err);
    return;
  }
  if (opts.quiet) return;
  toast({
    title: describe(set) + (editable.length === 1 ? ': ' + editable[0].name : ' · ' + plural(editable.length, 'photo')),
    message: field === 'favourite' ? 'Favourites are yours alone.' : 'Everyone who sees them sees it; lith and lithmakase read the same values.',
    action: {
      label: 'Undo',
      run: async () => {
        const groups = new Map<string, Entry[]>();
        for (const e of editable) {
          const k = JSON.stringify(before.get(e.id) ?? null);
          if (!groups.has(k)) groups.set(k, []);
          groups.get(k)!.push(e);
        }
        try {
          for (const [k, es] of groups) {
            const v = JSON.parse(k);
            for (const e of es) (annOf(e) as unknown as Record<string, unknown>)[field] = v;
            await send(es.map((e) => e.id), { [field]: field === 'favourite' ? !!v : v } as AnnotationSet);
          }
        } catch (err) {
          fail('Could not undo', err);
        }
      },
    },
  });
}

/** Keywords added to or removed from `list` (paths: ["Travel", "Portugal"]). */
export async function keywords(list: Entry[], add: string[][], remove: string[][] = []) {
  const editable = list.filter((e) => e.kind !== 'folder');
  if (!editable.length || (!add.length && !remove.length)) return;
  const before = new Map(editable.map((e) => [e.id, [...annOf(e).keywords]]));
  const key = (p: string[]) => p.join('/');
  for (const e of editable) {
    const a = annOf(e);
    const have = new Map(a.keywords.map((p) => [key(p), p]));
    for (const p of add) have.set(key(p), p);
    for (const p of remove) have.delete(key(p));
    a.keywords = [...have.values()].sort((x, y) => key(x).localeCompare(key(y)));
  }
  try {
    await send(editable.map((e) => e.id), { keywords: { add, remove } });
    toast({
      title: (add.length ? 'Added ' + add.map((p) => p[p.length - 1]).join(', ') : 'Removed ' + remove.map((p) => p[p.length - 1]).join(', ')) + (editable.length > 1 ? ' · ' + plural(editable.length, 'photo') : ''),
      message: 'Keywords are shared by everyone who sees the photos.',
      action: {
        label: 'Undo',
        run: async () => {
          for (const e of editable) annOf(e).keywords = before.get(e.id) || [];
          try {
            await send(editable.map((e) => e.id), { keywords: { add: remove, remove: add } });
          } catch (err) {
            fail('Could not undo', err);
          }
        },
      },
    });
  } catch (err) {
    for (const e of editable) annOf(e).keywords = before.get(e.id) || [];
    fail('Could not change the keywords', err);
  }
}

/** "Travel/Portugal/Lisbon" (or "Travel › Portugal") as a path. */
export function parsePath(text: string): string[] {
  return text
    .split(/\/|›|>/)
    .map((s) => s.trim())
    .filter(Boolean);
}

/**
 * The culling keys (lith, Lightroom, lithmakase): 0–5 rate, P pick, X reject, U unflag, 6–9 labels, H favourite.
 * Returns the change a key makes on `list`, or null.
 */
export function keyChange(e: KeyboardEvent, list: Entry[]): AnnotationSet | null {
  if (e.metaKey || e.ctrlKey || e.altKey) return null;
  const code = e.code;
  const digit = /^Digit([0-9])$/.exec(code)?.[1] ?? /^Numpad([0-9])$/.exec(code)?.[1];
  if (digit !== undefined) {
    const d = +digit;
    if (d <= 5) return { rating: d };
    const l = LABELS.find((x) => x.key === digit);
    if (!l) return null;
    // A label pressed again on photos that all have it clears it (Lightroom).
    const all = list.length > 0 && list.every((x) => x.annotations?.label === l.id);
    return { label: all ? null : l.id };
  }
  const k = e.key.toLowerCase();
  if (k === 'p') return { flag: 1 };
  if (k === 'x') return { flag: -1 };
  if (k === 'u') return { flag: 0 };
  if (k === 'h') return { favourite: !list.every((x) => x.annotations?.favourite) };
  return null;
}

/** Whether a key event belongs to a field being typed in. */
export function typing(e: KeyboardEvent): boolean {
  const t = e.target as HTMLElement | null;
  return !!t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable);
}

/** A colour label's name. */
export const labelName = (l: string | null | undefined) => LABELS.find((x) => x.id === (l || '').toLowerCase())?.name || l || '';

/** A change from the stream (topics=annotations) applied to the entries a screen shows. */
export function patchAnnotations(list: Iterable<Entry>, obj: { entry: string } & Partial<Annotations>) {
  for (const e of list) {
    if (e.id !== obj.entry) continue;
    const { entry: _, ...rest } = obj;
    e.annotations = { ...annOf(e), ...rest } as Annotations;
  }
}

/** A cover's focal point ("x,y", each 0–1) as CSS object-position; the centre when unset. */
export function focusPos(focus: unknown): string {
  const m = /^\s*([\d.]+)\s*,\s*([\d.]+)\s*$/.exec(typeof focus === 'string' ? focus : '');
  if (!m) return '50% 50%';
  const c = (v: string) => Math.max(0, Math.min(100, parseFloat(v) * 100)).toFixed(1) + '%';
  return c(m[1]) + ' ' + c(m[2]);
}

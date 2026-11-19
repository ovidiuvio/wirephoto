// The folder tree of the panel: children read when a folder is opened, kept for the visit, read again when the
// changes stream says a folder's contents changed.

import { SvelteMap, SvelteSet } from 'svelte/reactivity';
import { api, type Entry } from './api';
import { onChange, onFilled } from './changes.svelte';

export const children = new SvelteMap<string, Entry[] | 'loading' | 'error'>();
export const open = new SvelteSet<string>();

export async function load(id: string, force = false) {
  const have = children.get(id);
  if (!force && (have === 'loading' || Array.isArray(have))) return;
  if (!Array.isArray(have)) children.set(id, 'loading');
  try {
    const items = await api.entriesAll({ parent: id, kind: 'folder', sort: 'name' });
    children.set(id, items.filter((e) => !e.trashed));
  } catch {
    children.set(id, 'error');
  }
}

export function toggleOpen(id: string, on = !open.has(id)) {
  if (on) {
    open.add(id);
    void load(id);
  } else open.delete(id);
}

/** Opens every folder from the library's root down to `e`, so it shows in the tree. */
export async function reveal(e: Entry) {
  const chain: string[] = [];
  let cur: Entry | null = e;
  for (let guard = 0; cur?.parent && guard < 64; guard++) {
    chain.unshift(cur.parent);
    try {
      cur = await api.entry(cur.parent);
    } catch {
      break;
    }
  }
  for (const id of chain) toggleOpen(id, true);
}

let wired = false;
export function wireTree() {
  if (wired) return;
  wired = true;
  onChange((c) => {
    if (c.entry.kind !== 'folder' && c.type !== 'deleted') return;
    const p = c.entry.parent;
    if (p && children.has(p)) void load(p, true);
  });
  onFilled((parents) => {
    for (const p of parents) if (children.has(p)) void load(p, true);
  });
}

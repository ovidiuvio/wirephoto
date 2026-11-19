// The selection (docs/proposal-ui.md 1.3): survives scrolling, paging and a change of scope, so photos can be gathered
// from several days and folders before acting on them.

import { SvelteMap } from 'svelte/reactivity';
import type { Entry } from './api';

export const selection = new SvelteMap<string, Entry>();

/** The entry a Shift-click extends from. */
export const anchor = $state<{ id: string | null }>({ id: null });

export function toggle(e: Entry) {
  if (selection.has(e.id)) selection.delete(e.id);
  else selection.set(e.id, e);
  anchor.id = e.id;
}

export function selectAll(list: Entry[], on = true) {
  for (const e of list) {
    if (on) selection.set(e.id, e);
    else selection.delete(e.id);
  }
}

/** Extends from the anchor to `e` through `order` (the reading order), adding them all. */
export function extend(e: Entry, order: Entry[]) {
  const a = anchor.id ? order.findIndex((x) => x.id === anchor.id) : -1;
  const b = order.findIndex((x) => x.id === e.id);
  if (a < 0 || b < 0) return toggle(e);
  const [lo, hi] = a < b ? [a, b] : [b, a];
  for (let i = lo; i <= hi; i++) selection.set(order[i].id, order[i]);
  anchor.id = e.id;
}

export function clear() {
  selection.clear();
  anchor.id = null;
}

/** Drops entries that are gone (trashed, deleted elsewhere). */
export function forget(ids: Iterable<string>) {
  for (const id of ids) selection.delete(id);
}

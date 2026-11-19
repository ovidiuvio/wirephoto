// Toasts (docs/proposal-ui.md 2.6): bottom right, one at a time, 4.5 s, 8 s with an action. Say what happened and offer
// the undo; never ask first.

export interface Toast {
  id: number;
  title: string;
  message?: string;
  kind: 'ok' | 'error' | 'info';
  action?: { label: string; run: () => void | Promise<void> };
  action2?: { label: string; run: () => void | Promise<void> };
}

export const toasts = $state<{ current: Toast | null }>({ current: null });

let seq = 0;
let timer = 0;

export function toast(t: Omit<Toast, 'id' | 'kind'> & { kind?: Toast['kind'] }) {
  clearTimeout(timer);
  const next: Toast = { kind: 'ok', ...t, id: ++seq };
  toasts.current = next;
  const ms = next.action ? 8000 : next.kind === 'error' ? 7000 : 4500;
  timer = window.setTimeout(() => dismiss(next.id), ms);
}

export function dismiss(id?: number) {
  if (id === undefined || toasts.current?.id === id) toasts.current = null;
}

/** A failure, said with the server's `detail`. */
export function fail(title: string, e: unknown) {
  toast({ kind: 'error', title, message: e instanceof Error ? e.message : String(e) });
}

/** Keeps a toast up while the pointer is on it. */
export function hold() {
  clearTimeout(timer);
}
export function release() {
  const id = toasts.current?.id;
  if (id !== undefined) timer = window.setTimeout(() => dismiss(id), 3000);
}

// The shell's own state: what is open, row height, what the viewer steps through.

import type { Collection, Entry } from './api';
import { ROW_DEFAULT, ROW_DEFAULT_PHONE, ROW_MAX, ROW_MIN } from './layout';

const store = {
  get(k: string): string | null {
    try {
      return localStorage.getItem(k);
    } catch {
      return null;
    }
  },
  set(k: string, v: string) {
    try {
      localStorage.setItem(k, v);
    } catch {
      /* private mode */
    }
  },
};

const phone = () => typeof matchMedia !== 'undefined' && matchMedia('(max-width: 767px)').matches;

function savedRowHeight(): number {
  const v = Number(store.get('wirephoto.rowHeight'));
  return v >= ROW_MIN && v <= ROW_MAX ? v : phone() ? ROW_DEFAULT_PHONE : ROW_DEFAULT;
}

export const ui = $state({
  panel: store.get('wirephoto.panel') !== 'closed',
  info: store.get('wirephoto.info') === 'open',
  rowHeight: savedRowHeight(),
  palette: false,
  accountMenu: false,
  drawer: false,
  /** The upload dialog: files picked or dropped, waiting for where they go. */
  upload: null as null | { files: { rel: string; file: File }[]; folder?: string | null; album?: Collection | null },
  /** Where the current screen's uploads go when not chosen otherwise (a folder's view sets its folder). */
  uploadFolder: null as string | null,
  /** …and the album, when the screen is one (uploads land in its landing folder and join it). */
  uploadAlbum: null as Collection | null,
  /** The organising dialogs (albums picker, new album, keywords), over any screen; loaded when first used. */
  dialog: null as null | { kind: 'albums' | 'new-album' | 'keywords' | 'move'; entries: Entry[]; done?: (c?: Collection) => void; moved?: (ids: Set<string>, undo: boolean) => void },
  /** What the bottom bar says the screen shows ("Photos · 2,410"). */
  scope: { name: '', count: '' },
});

export function togglePanel(open = !ui.panel) {
  ui.panel = open;
  store.set('wirephoto.panel', open ? 'open' : 'closed');
}

export function toggleInfo(open = !ui.info) {
  ui.info = open;
  store.set('wirephoto.info', open ? 'open' : 'closed');
}

export function setRowHeight(h: number) {
  ui.rowHeight = Math.max(ROW_MIN, Math.min(ROW_MAX, Math.round(h)));
  store.set('wirephoto.rowHeight', String(ui.rowHeight));
}

/** What the viewer steps through with ← →: the grid it was opened from, in its order, and where Esc goes back to. */
export const viewer = $state<{ list: Entry[]; back: string; label: string }>({ list: [], back: '/photos', label: 'Photos' });

export function openViewer(list: Entry[], e: Entry, back: string, label: string) {
  viewer.list = list;
  viewer.back = back;
  viewer.label = label;
  return '/photo/' + encodeURIComponent(e.id);
}

export { store };

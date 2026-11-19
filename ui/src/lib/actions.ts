// Acting on entries the way the UI says it (2.1 principle 5): do it, say what happened, offer the undo.

import { api, type Entry } from './api';
import { plural } from './format';
import { session } from './session.svelte';
import { fail, toast } from './toast.svelte';

async function batched(reqs: { method: string; path: string; body?: unknown }[]) {
  const limit = session.info?.limits?.batch || 100;
  const out: { status: number; body: any }[] = [];
  for (let i = 0; i < reqs.length; i += limit) {
    const r = await api.batch(reqs.slice(i, i + limit));
    out.push(...(r.responses || []));
  }
  return out;
}

const what = (list: Entry[]) => {
  const folders = list.filter((e) => e.kind === 'folder').length;
  if (list.length === 1) return '“' + list[0].name + '”';
  if (folders === list.length) return plural(folders, 'folder');
  if (!folders) return plural(list.length, 'photo');
  return plural(list.length, 'item');
};

/** To the trash, with an Undo toast. Resolves to the IDs that went. */
export async function trash(list: Entry[], after?: (gone: Set<string>) => void, undone?: (back: Entry[]) => void): Promise<Set<string>> {
  const gone = new Set<string>();
  if (!list.length) return gone;
  try {
    const res = await batched(list.map((e) => ({ method: 'DELETE', path: '/v1/entries/' + encodeURIComponent(e.id) })));
    const failed: string[] = [];
    res.forEach((r, i) => {
      if (r.status < 300) gone.add(list[i].id);
      else failed.push(r.body?.detail || r.body?.title || 'status ' + r.status);
    });
    after?.(gone);
    const moved = list.filter((e) => gone.has(e.id));
    if (!moved.length) {
      toast({ kind: 'error', title: 'Nothing was moved to the trash', message: failed[0] });
      return gone;
    }
    toast({
      title: 'Moved ' + what(moved) + ' to the trash',
      message: failed.length ? failed.length + ' could not be: ' + failed[0] : 'Restore them from the trash, or undo now.',
      action: {
        label: 'Undo',
        run: async () => {
          const back = await restore(moved, true);
          undone?.(moved.filter((e) => back.has(e.id)));
        },
      },
    });
  } catch (e) {
    fail('Could not move to the trash', e);
  }
  return gone;
}

/** Back from the trash to where they were (a taken name gets the next free one). */
export async function restore(list: Entry[], quiet = false): Promise<Set<string>> {
  const back = new Set<string>();
  try {
    const res = await batched(list.map((e) => ({ method: 'PATCH', path: '/v1/entries/' + encodeURIComponent(e.id), body: { trashed: false } })));
    res.forEach((r, i) => {
      if (r.status < 300) back.add(list[i].id);
    });
    const failed = res.find((r) => r.status >= 300);
    if (failed) toast({ kind: 'error', title: back.size ? 'Some could not be restored' : 'Could not restore', message: failed.body?.detail || failed.body?.title });
    else if (!quiet) toast({ title: 'Restored ' + what(list), message: 'Back where they were.' });
  } catch (e) {
    fail('Could not restore', e);
  }
  return back;
}

/** Downloads: one file as it is; several one after the other (a zip comes later). */
export function download(list: Entry[]) {
  const withUrl = list.filter((e) => e.urls?.content);
  withUrl.slice(0, 50).forEach((e, i) => {
    setTimeout(() => {
      const a = document.createElement('a');
      a.href = e.urls!.content!;
      a.download = e.name;
      a.dataset.external = '';
      document.body.appendChild(a);
      a.click();
      a.remove();
    }, i * 350);
  });
  if (withUrl.length > 50) toast({ kind: 'info', title: 'Downloading the first 50', message: 'Several files at once come as a zip later.' });
}

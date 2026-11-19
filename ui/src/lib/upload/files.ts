// The files of a drop or a picker, each with its path below what was dropped (lith's transfers.js): a dropped
// folder keeps its shape. What macOS and Windows leave beside files is left out.

export interface Picked {
  rel: string;
  file: File;
}

const JUNK = /^(\.DS_Store|Thumbs\.db|desktop\.ini|\._.*|\.Spotlight-V100|\.Trashes|\.fseventsd)$/i;

/** Must be CALLED inside the drop event: a DataTransfer's items are readable only then. */
export function readDrop(dt: DataTransfer): Promise<Picked[]> {
  const items = Array.from(dt.items || []).filter((i) => i.kind === 'file');
  const roots = items.map((i) => (typeof i.webkitGetAsEntry === 'function' ? i.webkitGetAsEntry() : null));
  const loose = Array.from(dt.files || []);
  return (async () => {
    const out: Picked[] = [];
    for (let i = 0; i < Math.max(roots.length, loose.length); i++) {
      const r = roots[i];
      if (!r) {
        if (loose[i]) out.push({ rel: loose[i].name, file: loose[i] });
        continue;
      }
      await walk(r, '', out);
    }
    return out.filter((e) => !JUNK.test(e.rel.split('/').pop() || ''));
  })();
}

function walk(entry: FileSystemEntry, prefix: string, out: Picked[]): Promise<void> {
  if (JUNK.test(entry.name)) return Promise.resolve();
  if (entry.isFile) {
    return new Promise((res) =>
      (entry as FileSystemFileEntry).file(
        (f) => {
          out.push({ rel: prefix + entry.name, file: f });
          res();
        },
        () => res(),
      ),
    );
  }
  const reader = (entry as FileSystemDirectoryEntry).createReader();
  const next = () => new Promise<FileSystemEntry[]>((res) => reader.readEntries(res, () => res([])));
  return (async () => {
    const all: FileSystemEntry[] = [];
    // readEntries hands out a directory in batches until it returns an empty one.
    for (let batch = await next(); batch.length; batch = await next()) all.push(...batch);
    for (const e of all) await walk(e, prefix + entry.name + '/', out);
  })();
}

/** The files of an <input type=file> (multiple, or webkitdirectory: then each carries its path in the folder). */
export function readPicked(list: FileList | null): Picked[] {
  return Array.from(list || [])
    .map((f) => ({ rel: (f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name, file: f }))
    .filter((e) => !JUNK.test(e.rel.split('/').pop() || ''));
}

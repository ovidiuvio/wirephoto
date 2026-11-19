// The gallery's justified layout: lith's src/panels/photo-library/gallery-layout.js, ported as it is
// (docs/proposal-ui.md 2.7). Each photo keeps its shape; a row is scaled so its photos fill the width exactly, the last
// cell taking the rounding; a group's last row is left at the target height rather than blown up. No DOM.

export const UNKNOWN_RATIO = 3 / 2;
export const MAX_RATIO = 4;
export const MIN_RATIO = 0.25;

export const ROW_MIN = 100;
export const ROW_MAX = 320;
export const ROW_DEFAULT = 180;
export const ROW_DEFAULT_PHONE = 120;
export const GAP = 4;
export const HEADER = 46;
export const PAD = 16;

export interface Sized {
  id: string;
  ratio?: number | null;
}

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Group<T extends Sized> {
  key: string;
  items: T[];
}

export function ratioOf(p: Sized): number {
  const r = p.ratio;
  return Math.max(MIN_RATIO, Math.min(MAX_RATIO, r && isFinite(r) && r > 0 ? r : UNKNOWN_RATIO));
}

export interface Justified<T extends Sized> {
  height: number;
  headers: { group: Group<T>; top: number }[];
  boxes: Map<string, Box>;
  order: T[];
}

/**
 * Places `groups` in a column `width` wide: rows of target height `rowH`, `gap` between cells, `header` px above each
 * group, `pad` on either side. `order` is the reading order, which is also the viewer's ← → order.
 */
export function justify<T extends Sized>(groups: Group<T>[], width: number, rowH: number, gap: number, header: number, pad: number): Justified<T> {
  const boxes = new Map<string, Box>();
  const headers: { group: Group<T>; top: number }[] = [];
  const order: T[] = [];
  const inner = Math.max(1, width - 2 * pad);
  let y = 0;
  for (const g of groups) {
    headers.push({ group: g, top: y });
    y += header;
    let row: T[] = [];
    let sum = 0;
    const place = (h: number, stretch: boolean) => {
      let x = pad;
      row.forEach((p, i) => {
        const last = i === row.length - 1;
        // the row's last cell takes the rounding remainder, so a justified row ends exactly at the edge
        const w = stretch && last ? pad + inner - x : Math.round(ratioOf(p) * h);
        boxes.set(p.id, { x, y, w, h: Math.round(h) });
        order.push(p);
        x += w + gap;
      });
      y += Math.round(h) + gap;
      row = [];
      sum = 0;
    };
    for (const p of g.items) {
      row.push(p);
      sum += ratioOf(p);
      const h = (inner - gap * (row.length - 1)) / sum;
      if (h <= rowH) place(h, true);
    }
    if (row.length) place(Math.min(rowH, (inner - gap * (row.length - 1)) / sum), false);
    y += gap * 2;
  }
  return { height: y, headers, boxes, order };
}

/**
 * The height a group of `count` photos of mean shape `aspect` will take before its photos are known (the timeline
 * index gives both), so the whole scroll is the right length at once. Close, not exact: the real rows replace it.
 */
export function estimateHeight(count: number, aspect: number, width: number, rowH: number, gap: number, header: number, pad: number): number {
  if (count <= 0) return header + gap * 2;
  const inner = Math.max(1, width - 2 * pad);
  const a = Math.max(MIN_RATIO, Math.min(MAX_RATIO, aspect > 0 && isFinite(aspect) ? aspect : UNKNOWN_RATIO));
  // A row closes with the first photo that brings its height to the target or under (as justify does): that many
  // per row, at the height they then get; the rest make a last row at the target height.
  const perRow = Math.max(1, Math.ceil((inner + gap) / (a * rowH + gap)));
  const fullRows = Math.floor(count / perRow);
  const rest = count - fullRows * perRow;
  const rowHeight = (inner - gap * (perRow - 1)) / (perRow * a);
  let h = fullRows * (Math.round(rowHeight) + gap);
  if (rest > 0) h += Math.round(Math.min(rowH, (inner - gap * (rest - 1)) / (rest * a))) + gap;
  return header + h + gap * 2;
}

/** The preview size for a cell: its long edge times the device pixel ratio, from the server's sizes. */
export function previewSize(w: number, h: number, dpr: number, sizes: number[] = [160, 320, 480, 640, 1280]): number {
  const need = Math.max(w, h) * dpr;
  for (const s of sizes) if (s >= need) return s;
  return sizes[sizes.length - 1];
}

/** The first index whose `tops[i] + heights[i]` is after `y` (binary search over stacked blocks). */
export function firstVisible(tops: number[], heights: number[], y: number): number {
  let lo = 0;
  let hi = tops.length - 1;
  let ans = tops.length;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (tops[mid] + heights[mid] > y) {
      ans = mid;
      hi = mid - 1;
    } else lo = mid + 1;
  }
  return ans;
}

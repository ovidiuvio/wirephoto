import { describe, expect, it } from 'vitest';
import { estimateHeight, firstVisible, justify, previewSize, ratioOf, type Sized } from './layout';

const photos = (ratios: (number | null)[], prefix = 'p'): Sized[] => ratios.map((r, i) => ({ id: prefix + i, ratio: r }));

describe('justify (lith gallery-layout.js)', () => {
  it('fills every full row to the edge exactly, the last cell taking the rounding', () => {
    const items = photos([1.5, 0.67, 1.5, 1.33, 0.75, 1.78, 1.5, 1, 1.5, 0.67, 1.5, 2.2, 1.33, 0.8]);
    const width = 1000;
    const { boxes } = justify([{ key: 'd', items }], width, 180, 4, 46, 16);
    const rows = new Map<number, { x: number; w: number }[]>();
    for (const b of boxes.values()) {
      if (!rows.has(b.y)) rows.set(b.y, []);
      rows.get(b.y)!.push(b);
    }
    const ys = [...rows.keys()].sort((a, b) => a - b);
    // every row but the last ends on the inner edge
    for (const y of ys.slice(0, -1)) {
      const r = rows.get(y)!.sort((a, b) => a.x - b.x);
      const last = r[r.length - 1];
      expect(r[0].x).toBe(16);
      expect(last.x + last.w).toBe(width - 16);
      // gaps of 4 between cells
      for (let i = 1; i < r.length; i++) expect(r[i].x).toBe(r[i - 1].x + r[i - 1].w + 4);
    }
  });

  it('keeps rows no taller than the target, and leaves the last row at the target height', () => {
    const items = photos([1.5, 1.5, 1.5, 1.5, 1.5]);
    const { boxes } = justify([{ key: 'd', items }], 1000, 180, 4, 46, 16);
    const hs = [...boxes.values()].map((b) => b.h);
    hs.forEach((h) => expect(h).toBeLessThanOrEqual(180));
    // 3 photos of 1.5 at 180 high are 810 + gaps, under 968: the row only closes at 4 photos
    const last = [...boxes.values()].pop()!;
    expect(last.h).toBe(180);
    expect(last.w).toBe(Math.round(1.5 * 180));
  });

  it('places groups one under the other: header, rows, then twice the gap', () => {
    const a = photos([1.5, 1.5], 'a');
    const b = photos([1.5], 'b');
    const r = justify([{ key: 'a', items: a }, { key: 'b', items: b }], 1000, 180, 4, 46, 16);
    expect(r.headers[0].top).toBe(0);
    // group a: header 46, one unstretched row of 180 + gap 4, then gap * 2
    expect(r.headers[1].top).toBe(46 + 180 + 4 + 8);
    expect(r.boxes.get('b0')!.y).toBe(r.headers[1].top + 46);
    expect(r.height).toBe(r.headers[1].top + 46 + 180 + 4 + 8);
    expect(r.order.map((p) => p.id)).toEqual(['a0', 'a1', 'b0']);
  });

  it('matches lith for the same inputs', () => {
    // Computed with lith's gallery-layout.js justify([{items}], 800, 160, 4, 46, 16).
    const a = justify([{ key: 'd', items: photos([1.5, 0.75, 1, 2, 1.5, 0.5]) }], 800, 160, 4, 46, 16);
    expect([...a.boxes.values()]).toEqual([
      { x: 16, y: 46, w: 216, h: 144 },
      { x: 236, y: 46, w: 108, h: 144 },
      { x: 348, y: 46, w: 144, h: 144 },
      { x: 496, y: 46, w: 288, h: 144 },
      { x: 16, y: 194, w: 240, h: 160 },
      { x: 260, y: 194, w: 80, h: 160 },
    ]);
    expect(a.height).toBe(366);
    // Computed with lith's justify([{items}], 1000, 180, 4, 46, 16).
    const b = justify([{ key: 'd', items: photos([1.5, 0.67, 1.5, 1.33, 0.75, 1.78, 1.5, 1, 1.5, 0.67, 1.5, 2.2, 1.33, 0.8]) }], 1000, 180, 4, 46, 16);
    expect([...b.boxes.values()]).toEqual([
      { x: 16, y: 46, w: 248, h: 166 }, { x: 268, y: 46, w: 111, h: 166 }, { x: 383, y: 46, w: 248, h: 166 },
      { x: 635, y: 46, w: 220, h: 166 }, { x: 859, y: 46, w: 125, h: 166 },
      { x: 16, y: 216, w: 294, h: 165 }, { x: 314, y: 216, w: 248, h: 165 }, { x: 566, y: 216, w: 165, h: 165 },
      { x: 735, y: 216, w: 249, h: 165 },
      { x: 16, y: 385, w: 112, h: 168 }, { x: 132, y: 385, w: 252, h: 168 }, { x: 388, y: 385, w: 369, h: 168 },
      { x: 761, y: 385, w: 223, h: 168 },
      { x: 16, y: 557, w: 144, h: 180 },
    ]);
    expect(b.height).toBe(749);
  });

  it('clamps shapes to 0.25–4 and counts an unknown one as 3:2', () => {
    expect(ratioOf({ id: 'x', ratio: 10 })).toBe(4);
    expect(ratioOf({ id: 'x', ratio: 0.1 })).toBe(0.25);
    expect(ratioOf({ id: 'x', ratio: null })).toBe(1.5);
    expect(ratioOf({ id: 'x', ratio: NaN })).toBe(1.5);
    expect(ratioOf({ id: 'x' })).toBe(1.5);
  });

  it('has no rows for an empty group', () => {
    const r = justify([{ key: 'e', items: [] }], 800, 180, 4, 46, 16);
    expect(r.height).toBe(46 + 8);
    expect(r.boxes.size).toBe(0);
  });
});

describe('estimateHeight', () => {
  it('is close to the real layout for photos of one shape', () => {
    for (const count of [1, 7, 40, 300]) {
      const items = photos(new Array(count).fill(1.5));
      const real = justify([{ key: 'd', items }], 1200, 180, 4, 46, 16).height;
      const est = estimateHeight(count, 1.5, 1200, 180, 4, 46, 16);
      expect(Math.abs(est - real) / real).toBeLessThan(0.12);
    }
  });
});

describe('previewSize', () => {
  it('follows the long edge times the pixel ratio', () => {
    expect(previewSize(150, 100, 2)).toBe(320);
    expect(previewSize(240, 160, 2)).toBe(480);
    expect(previewSize(270, 180, 2)).toBe(640);
    expect(previewSize(270, 180, 1)).toBe(320);
    expect(previewSize(2000, 1000, 2)).toBe(1280);
  });
});

describe('firstVisible', () => {
  it('finds the first block reaching past y', () => {
    const tops = [0, 100, 250, 400];
    const hs = [100, 150, 150, 50];
    expect(firstVisible(tops, hs, 0)).toBe(0);
    expect(firstVisible(tops, hs, 99)).toBe(0);
    expect(firstVisible(tops, hs, 100)).toBe(1);
    expect(firstVisible(tops, hs, 260)).toBe(2);
    expect(firstVisible(tops, hs, 1000)).toBe(4);
  });
});

import { describe, expect, it } from 'vitest';
import { badge, bytes, dayLabel, dayOf, duration } from './format';

describe('format', () => {
  it('says days the way people do', () => {
    const now = new Date(2026, 10, 19, 12);
    expect(dayLabel('2026-11-19', now)).toBe('Today');
    expect(dayLabel('2026-11-18', now)).toBe('Yesterday');
    expect(dayLabel('2026-10-12', now)).not.toMatch(/2026/);
    expect(dayLabel('2024-10-12', now)).toMatch(/2024/);
    expect(dayLabel('', now)).toBe('No date');
  });

  it('takes the day of a capture time as written, offset or not', () => {
    expect(dayOf('2026-10-12T23:30:00')).toBe('2026-10-12');
    expect(dayOf('2026-10-12T23:30:00-05:00')).toBe('2026-10-12');
  });

  it('sizes and durations', () => {
    expect(bytes(46_000_000)).toBe('46.0 MB');
    expect(bytes(1_200_000_000)).toBe('1.20 GB');
    expect(duration(1440)).toBe('24 min');
    expect(badge('raw', 'DSC1.ARW')).toBe('RAW');
    expect(badge('image', 'IMG_1.HEIC')).toBe('HEIC');
    expect(badge('image', 'IMG_1.jpg')).toBe('');
    expect(badge('video', 'a.mp4', 42)).toBe('0:42');
  });
});

import { parseSize } from './format';
describe('parseSize', () => {
  it('reads sizes as people type them', () => {
    expect(parseSize('500 GB')).toBe(500e9);
    expect(parseSize('1.5TB')).toBe(1.5e12);
    expect(parseSize('200m')).toBe(200e6);
    expect(parseSize('1024')).toBe(1024);
    expect(parseSize('')).toBe(null);
    expect(parseSize('lots')).toBe(null);
  });
});

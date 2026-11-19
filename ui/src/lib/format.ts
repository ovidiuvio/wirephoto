// Numbers, sizes and dates the way the UI says them (lith's voice: plain, short).

const NUM = new Intl.NumberFormat(undefined);
export const n = (v: number | null | undefined) => NUM.format(Math.round(v || 0));

/** 1,234 → "1.2 k" when it is long; small numbers as they are. */
export function compact(v: number): string {
  if (v >= 1e6) return (v / 1e6).toFixed(v >= 1e7 ? 0 : 1) + ' M';
  if (v >= 1e4) return (v / 1e3).toFixed(v >= 1e5 ? 0 : 1) + ' k';
  return n(v);
}

export function bytes(b: number | null | undefined): string {
  b = b || 0;
  if (b >= 1e12) return (b / 1e12).toFixed(b >= 1e13 ? 1 : 2) + ' TB';
  if (b >= 1e9) return (b / 1e9).toFixed(b >= 1e10 ? 1 : 2) + ' GB';
  if (b >= 1e6) return (b / 1e6).toFixed(b >= 1e8 ? 0 : 1) + ' MB';
  if (b >= 1e3) return Math.round(b / 1e3) + ' KB';
  return b + ' B';
}

export const rate = (bps: number) => (bps > 0 ? bytes(bps) + '/s' : '');

export const plural = (count: number, one: string, many = one + 's') => n(count) + ' ' + (count === 1 ? one : many);

export function pct(done: number, total: number): number {
  if (!total) return 100;
  return Math.max(0, Math.min(100, Math.floor((100 * done) / total)));
}

/** Seconds as "24 min", "15 h", "3 days". */
export function duration(secs: number): string {
  if (!isFinite(secs) || secs <= 0) return '';
  if (secs < 90) return Math.round(secs) + ' s';
  if (secs < 5400) return Math.round(secs / 60) + ' min';
  if (secs < 172800) return Math.round(secs / 3600) + ' h';
  return Math.round(secs / 86400) + ' days';
}

/** Since a time: "up 6 days 4 h". */
export function uptime(secs: number): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d) return d + (d === 1 ? ' day ' : ' days ') + h + ' h';
  if (h) return h + ' h ' + m + ' min';
  return m + ' min';
}

/** A Unix time relative to now: "just now", "5 min ago", "3 h ago", "12 Oct". */
export function ago(unix: number | null | undefined, now = Date.now() / 1000): string {
  if (!unix) return 'never';
  const s = now - unix;
  if (s < 45) return 'just now';
  if (s < 3600) return Math.round(s / 60) + ' min ago';
  if (s < 86400) return Math.round(s / 3600) + ' h ago';
  if (s < 7 * 86400) return Math.round(s / 86400) + (Math.round(s / 86400) === 1 ? ' day ago' : ' days ago');
  return shortDate(new Date(unix * 1000));
}

const SHORT = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short' });
const SHORT_Y = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', year: 'numeric' });
export function shortDate(d: Date, now = new Date()): string {
  return (d.getFullYear() === now.getFullYear() ? SHORT : SHORT_Y).format(d);
}

const TIME = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit' });
const DAYTIME = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
/** An audit time: "12:04:51" today, "12 Oct 09:30" before. */
export function clock(unix: number): string {
  const d = new Date(unix * 1000);
  return d.toDateString() === new Date().toDateString() ? TIME.format(d) : DAYTIME.format(d);
}

const FULL = new Intl.DateTimeFormat(undefined, { weekday: 'short', day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' });
/** A capture or file time, in full: "Sat 12 Oct 2026, 09:14". */
export function fullDate(iso: string | undefined): string {
  if (!iso) return '';
  const t = parseTaken(iso);
  return t === null ? iso : FULL.format(new Date(t));
}

/**
 * A capture time as milliseconds. Times without an offset (most cameras) are the camera's local time and are read as
 * this browser's local time, which is what a day header should show.
 */
export function parseTaken(iso: string | undefined | null): number | null {
  if (!iso) return null;
  const t = Date.parse(iso);
  return isNaN(t) ? null : t;
}

/** The local day of a capture time: "2026-10-12". With an offset, the day where it was taken. */
export function dayOf(iso: string): string {
  const m = /^(\d{4}-\d{2}-\d{2})/.exec(iso);
  return m ? m[1] : '';
}

const DAY = new Intl.DateTimeFormat(undefined, { weekday: 'short', day: 'numeric', month: 'short' });
const DAY_YEAR = new Intl.DateTimeFormat(undefined, { weekday: 'short', day: 'numeric', month: 'short', year: 'numeric' });

const pad = (v: number) => String(v).padStart(2, '0');
export const isoDay = (d: Date) => d.getFullYear() + '-' + pad(d.getMonth() + 1) + '-' + pad(d.getDate());

/** "Today", "Yesterday", "Sat 12 Oct" this year, "Sat 12 Oct 2024" before it; `day` is "YYYY-MM-DD". */
export function dayLabel(day: string, now = new Date()): string {
  if (!day) return 'No date';
  const [y, m, d] = day.split('-').map(Number);
  const date = new Date(y, m - 1, d);
  if (day === isoDay(now)) return 'Today';
  const yest = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  if (day === isoDay(yest)) return 'Yesterday';
  return (y === now.getFullYear() ? DAY : DAY_YEAR).format(date);
}

const MONTH = new Intl.DateTimeFormat(undefined, { month: 'short' });
const MONTH_YEAR = new Intl.DateTimeFormat(undefined, { month: 'long', year: 'numeric' });
export const monthShort = (y: number, m: number) => MONTH.format(new Date(y, m - 1, 1));
export const monthLong = (y: number, m: number) => MONTH_YEAR.format(new Date(y, m - 1, 1));

export function initials(name: string): string {
  const parts = String(name || '?').trim().split(/\s+/);
  return ((parts[0]?.[0] || '?') + (parts.length > 1 ? parts[parts.length - 1][0] : '')).toUpperCase();
}

/** A soft tint from a name, for avatars. */
export function tint(name: string): string {
  let h = 0;
  for (const c of String(name)) h = (h * 31 + c.charCodeAt(0)) % 360;
  return `hsl(${h}, 45%, 78%)`;
}

export const kindLabel: Record<string, string> = { image: 'Photo', raw: 'RAW', video: 'Video', folder: 'Folder', other: 'File' };

/** The badge a cell shows: RAW, HEIC, the video's duration. */
export function badge(kind: string, name: string, durationSecs?: number): string {
  if (kind === 'raw') return 'RAW';
  if (kind === 'video') {
    if (!durationSecs) return 'VIDEO';
    const m = Math.floor(durationSecs / 60);
    return m + ':' + pad(Math.round(durationSecs % 60));
  }
  const ext = name.split('.').pop()?.toUpperCase() || '';
  return ext === 'HEIC' || ext === 'HEIF' || ext === 'AVIF' || ext === 'PNG' || ext === 'GIF' ? ext : '';
}

/** "500 GB", "1.5TB", "200M", "1048576" as bytes (decimal units, as the server's sizes); null when empty or unreadable. */
export function parseSize(text: string): number | null {
  const m = /^\s*([\d.]+)\s*([kmgt]?)(i?b?)?\s*$/i.exec(text || '');
  if (!m) return null;
  const v = parseFloat(m[1]);
  if (!isFinite(v)) return null;
  const mult: Record<string, number> = { '': 1, k: 1e3, m: 1e6, g: 1e9, t: 1e12 };
  return Math.round(v * mult[m[2].toLowerCase()]);
}

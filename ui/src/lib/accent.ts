// The accent colour (docs/proposal-ui.md 2.3): lith's ten presets and every accent token derived from one colour,
// exactly as lith's src/ui/accent.js does. Kept per device for now; per user on the server later.

export type RGB = [number, number, number];

export const ACCENTS: { id: string; label: string; rgb: RGB }[] = [
  { id: 'sage', label: 'Sage', rgb: [96, 186, 168] },
  { id: 'amber', label: 'Amber', rgb: [232, 166, 72] },
  { id: 'graphite', label: 'Graphite', rgb: [226, 226, 230] },
  { id: 'steel', label: 'Steel', rgb: [112, 158, 206] },
  { id: 'iris', label: 'Iris', rgb: [140, 146, 255] },
  { id: 'moss', label: 'Moss', rgb: [150, 178, 98] },
  { id: 'clay', label: 'Clay', rgb: [214, 134, 104] },
  { id: 'rose', label: 'Rose', rgb: [222, 132, 160] },
  { id: 'sand', label: 'Sand', rgb: [208, 186, 142] },
  { id: 'azure', label: 'Azure', rgb: [10, 132, 255] },
];

export const DEFAULT_ACCENT = 'sage';
const KEY = 'wirephoto.accent';

const mix = (a: RGB, b: RGB, t: number): RGB => a.map((v, i) => Math.round(v + (b[i] - v) * t)) as RGB;

function luminance(rgb: RGB) {
  const lin = rgb.map((v) => {
    v /= 255;
    return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
}

const contrast = (a: RGB, b: RGB) => {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
};

export const toHex = (rgb: RGB) => '#' + rgb.map((v) => Math.max(0, Math.min(255, v)).toString(16).padStart(2, '0')).join('');

export function parseHex(text: string): RGB | null {
  const m = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(String(text || '').trim());
  if (!m) return null;
  const h = m[1].length === 3 ? m[1].replace(/./g, '$&$&') : m[1];
  return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as RGB;
}

/** A preset id or a custom '#rrggbb'; anything else is Sage. */
export function accentRgb(value: string | null | undefined): RGB {
  const preset = ACCENTS.find((a) => a.id === value);
  if (preset) return preset.rgb;
  return parseHex(value || '') || ACCENTS[0].rgb;
}

/** Every accent token from one colour: hover, deep, the text on a fill (the better WCAG contrast), slider track. */
export function deriveAccent(rgb: RGB): Record<string, string> {
  const ink = mix(rgb, [0, 0, 0], 0.88);
  return {
    '--accent-rgb': rgb.join(', '),
    '--accent-hover-rgb': mix(rgb, [255, 255, 255], 0.22).join(', '),
    '--accent-deep': toHex(mix(rgb, [0, 0, 0], 0.32)),
    '--on-accent': contrast([255, 255, 255], rgb) >= contrast(ink, rgb) ? '#ffffff' : toHex(ink),
    '--slider-track': toHex(mix([44, 44, 46], rgb, 0.07)),
  };
}

export function applyAccent(value: string | null | undefined, root: HTMLElement = document.documentElement) {
  const tokens = deriveAccent(accentRgb(value));
  for (const k in tokens) root.style.setProperty(k, tokens[k]);
}

export function savedAccent(): string {
  try {
    return localStorage.getItem(KEY) || DEFAULT_ACCENT;
  } catch {
    return DEFAULT_ACCENT;
  }
}

export function saveAccent(value: string) {
  try {
    localStorage.setItem(KEY, value);
  } catch {
    /* private mode: this page only */
  }
  applyAccent(value);
}

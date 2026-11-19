// A QR code as one SVG path (dark modules in runs), from qrcode-generator, loaded when first needed.

export async function qrPath(text: string): Promise<{ d: string; size: number }> {
  const { default: qrcode } = await import('qrcode-generator');
  const q = qrcode(0, 'M');
  q.addData(text);
  q.make();
  const c = q.getModuleCount();
  let d = '';
  for (let r = 0; r < c; r++) {
    for (let x = 0; x < c; x++) {
      if (!q.isDark(r, x)) continue;
      let w = 1;
      while (x + w < c && q.isDark(r, x + w)) w++;
      d += 'M' + x + ' ' + r + 'h' + w + 'v1h-' + w + 'z';
      x += w - 1;
    }
  }
  return { d, size: c };
}

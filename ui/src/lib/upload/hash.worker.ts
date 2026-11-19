// SHA-256 off the page's thread (Web Crypto, secure contexts only: an http:// page on the LAN has none, and its
// files simply go up without a duplicate check).
self.onmessage = async (e: MessageEvent<{ id: number; file: File }>) => {
  const { id, file } = e.data;
  try {
    const digest = await crypto.subtle.digest('SHA-256', await file.arrayBuffer());
    const a = new Uint8Array(digest);
    let s = '';
    for (let i = 0; i < a.length; i++) s += (a[i] < 16 ? '0' : '') + a[i].toString(16);
    (self as unknown as Worker).postMessage({ id, hex: s });
  } catch (err) {
    (self as unknown as Worker).postMessage({ id, error: String((err as Error)?.message || err) });
  }
};

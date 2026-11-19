// A small router over the History API: the path is the screen, the query its state. Links are plain <a href="/…">;
// a click on one is taken over here (App.svelte), so the page never reloads.

export interface Route {
  path: string;
  parts: string[];
  query: URLSearchParams;
}

function read(): Route {
  const path = decodeURI(location.pathname).replace(/\/+$/, '') || '/';
  return { path, parts: path.split('/').filter(Boolean), query: new URLSearchParams(location.search) };
}

const first = read();
/**
 * `route` is the URL; `page` the screen under the viewer: the last route that is not /photo/<id>, so the grid a photo
 * was opened from stays as it was (scroll, loaded days) while the viewer is over it.
 */
export const router = $state<{ route: Route; page: Route }>({ route: first, page: first.parts[0] === 'photo' ? { path: '/photos', parts: ['photos'], query: new URLSearchParams() } : first });

const listeners = new Set<(r: Route) => void>();

export function navigate(to: string, opts: { replace?: boolean; state?: unknown } = {}) {
  const url = new URL(to, location.href);
  if (url.origin !== location.origin) {
    location.href = to;
    return;
  }
  const next = url.pathname + url.search + url.hash;
  if (next === location.pathname + location.search + location.hash && !opts.replace) return;
  if (opts.replace) history.replaceState(opts.state ?? history.state, '', next);
  else history.pushState(opts.state ?? { inApp: true }, '', next);
  update();
}

/** Changes the query of the current URL without a new history entry (a filter, a tab). */
export function setQuery(params: Record<string, string | null | undefined>) {
  const q = new URLSearchParams(location.search);
  for (const [k, v] of Object.entries(params)) {
    if (v === null || v === undefined || v === '') q.delete(k);
    else q.set(k, v);
  }
  const s = q.toString();
  history.replaceState(history.state, '', location.pathname + (s ? '?' + s : '') + location.hash);
  update();
}

function update() {
  router.route = read();
  if (router.route.parts[0] !== 'photo') router.page = router.route;
  listeners.forEach((fn) => fn(router.route));
}

export function onRoute(fn: (r: Route) => void) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function startRouter() {
  addEventListener('popstate', update);
  // Internal links: same origin, no modifier keys, no target, not a download.
  document.addEventListener('click', (e) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    const a = (e.target as Element | null)?.closest?.('a');
    if (!a || !a.href || a.target || a.hasAttribute('download') || a.dataset.external !== undefined) return;
    const url = new URL(a.href);
    if (url.origin !== location.origin) return;
    if (/^\/(v1|auth|healthz)(\/|$)/.test(url.pathname)) return;
    e.preventDefault();
    navigate(url.pathname + url.search + url.hash);
  });
}

/** Back to where the person came from inside the app, else to `fallback`. */
export function back(fallback: string) {
  if (history.state && (history.state as { inApp?: boolean }).inApp) history.back();
  else navigate(fallback);
}

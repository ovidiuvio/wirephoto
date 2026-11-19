# wirephoto web UI

The single-page app the server embeds and serves at `/` (see `crates/wirephoto/src/http/ui.rs` and
`docs/proposal-ui.md`). Svelte 5 (runes) and TypeScript, built with Vite into `dist/`.

## Build

```sh
npm ci
npm run build      # dist/index.html and dist/assets/* (hashed); prints each first screen's gzipped JS and fails
                   # over the budgets: the app 150 KB, the guest page 40 KB
```

`dist/.gitkeep` stays: the build empties `dist/` itself (`scripts/clean.mjs`) instead of Vite's `emptyOutDir`.
A release build of the server embeds `dist/`; a debug build reads it from disk, so a rebuilt UI shows on reload.

## Develop

Run a wirephoto locally on `127.0.0.1:18443` (`listen = "127.0.0.1:18443"` in its config), then:

```sh
npm run dev        # http://localhost:5173, with /v1, /auth and /healthz sent to the server
```

`WIREPHOTO_URL=http://host:port npm run dev` points the proxy elsewhere.

## Check and test

```sh
npm run check      # svelte-check, warnings fail it
npm test           # Vitest: the justified layout (checked against lith's), accents, formatting
```

## Where things are

| | |
|---|---|
| `src/styles/tokens.css` | lith's tokens (colours, radii, motion, z-index); accents are set on `<html>` by `lib/accent.ts` |
| `src/styles/app.css` | the shared components: toolbar, rail, panel, bands, buttons, segmented controls, toggles, modals, toasts, grid, scrubber, drawer, phone layout |
| `src/main.ts` | Picks one of two apps: the guest page at `/s/<token>` (`src/guest/`, its own small chunk) or the signed-in app (`src/app.ts`) |
| `src/lib/api.ts` | the API client: same origin, the session cookie, `X-Wirephoto: 1` on every write, problem+json errors |
| `src/lib/layout.ts` | lith's justified rows (`gallery-layout.js`), the height estimate for days not loaded yet |
| `src/lib/timeline.svelte.ts` | the timeline's days: from `GET /v1/timeline` when the server has it, else listed newest first |
| `src/lib/upload/engine.ts` | uploads as lith does them: SHA-256 in a worker, duplicates by `/v1/batch`, tus with resume, three lanes |
| `src/lib/router.svelte.ts` | the History API router; `router.page` is the screen under the viewer |
| `src/lib/organise.svelte.ts` | Ratings, flags, labels, keywords and favourites on a selection, with Undo; the culling keys |
| `src/lib/changes.svelte.ts` | The changes stream (`coalesce`, `topics=entries,collections,annotations`) |
| `src/components/` | The shell, the grid, the selection bar, the album picker, the share dialog, the upload dialog and drawer |
| `src/pages/` | Photos, Folders, Viewer, Albums and one album, Search, Keywords, Duplicates, Shared, Trash, Overview, Activity, Settings (Account, Libraries, Keys, Users, server settings), Setup, Login, Invite |
| `src/guest/` | The guest gallery for share links: justified grid, viewer, password, Download all |

Inter is bundled (`@fontsource-variable/inter`); nothing is loaded from elsewhere, and nothing needs `eval` or inline
scripts, so the server's CSP (`default-src 'self'`) holds.

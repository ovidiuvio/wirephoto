import { defineConfig } from 'vitest/config';

declare const process: { env: Record<string, string | undefined> };
import { svelte } from '@sveltejs/vite-plugin-svelte';

// `npm run dev` serves the UI with hot reload and sends the API to a wirephoto running locally
// (`wirephoto -c <config> serve` with listen = "127.0.0.1:18443").
const server = process.env.WIREPHOTO_URL || 'http://127.0.0.1:18443';

export default defineConfig({
  plugins: [svelte()],
  build: {
    outDir: 'dist',
    // dist/.gitkeep stays: scripts/clean.mjs empties dist/assets before each build instead.
    emptyOutDir: false,
    target: 'es2022',
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    chunkSizeWarningLimit: 400,
  },
  worker: { format: 'es' },
  server: {
    port: 5173,
    proxy: {
      '/v1': { target: server, changeOrigin: false },
      '/auth': { target: server, changeOrigin: false },
      '/healthz': { target: server, changeOrigin: false },
    },
  },
  test: {
    include: ['src/**/*.test.ts'],
    environment: 'node',
  },
});

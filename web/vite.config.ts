// SPDX-License-Identifier: AGPL-3.0-or-later
import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// The dev server proxies the API to a running `rustytavern` (default port).
const server = process.env.RT_SERVER ?? 'http://127.0.0.1:8800';

export default defineConfig({
  plugins: [svelte()],
  // Component tests mount Svelte in a DOM (happy-dom), which needs the
  // browser build of svelte rather than the server one Node would pick.
  resolve: process.env.VITEST ? { conditions: ['browser'] } : undefined,
  build: {
    // The oldest engines the desktop shell and phones run: WebKit on macOS
    // and Linux (ARCHITECTURE.md 14). Chrome-only features are not used.
    target: ['safari15', 'chrome100', 'firefox100'],
    // Mobile WebViews do badly with modulepreload (ARCHITECTURE.md 2.1).
    modulePreload: false,
    sourcemap: false,
    assetsInlineLimit: 0,
  },
  server: {
    proxy: { '/api': { target: server, changeOrigin: false } },
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts'],
  },
});

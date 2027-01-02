// SPDX-License-Identifier: AGPL-3.0-or-later
import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { connectPage } from './src/connect/build.ts';
import { stHost } from './src/st-host/build.ts';
import { distDir } from './src/dist-dir.ts';
import { bundledPackages } from './src/bundled-packages.ts';
import { svelteTesting } from '@testing-library/svelte/vite';

// The dev server proxies the API to a running `rustytavern` (default port).
const server = process.env.RT_SERVER ?? 'http://127.0.0.1:8800';

// The oldest engines the desktop shell and phones run: WebKit on macOS
// and Linux (ARCHITECTURE.md 14). Chrome-only features are not used.
const target = ['safari15', 'chrome100', 'firefox100'];

export default defineConfig({
  // svelteTesting only acts under vitest: it resolves Svelte's browser build
  // for component tests and cleans up the DOM after each one.
  plugins: [svelte(), svelteTesting(), bundledPackages('main'), stHost(target), connectPage(target)],
  build: {
    outDir: distDir,
    emptyOutDir: true,
    target,
    // Mobile WebViews do badly with modulepreload (ARCHITECTURE.md 2.1).
    modulePreload: false,
    sourcemap: false,
    assetsInlineLimit: 0,
  },
  server: {
    // The extension runtime is in sdk/ui, beside this folder.
    fs: { allow: ['..'] },
    proxy: { '/api': { target: server, changeOrigin: false }, '^/st/': { target: server, changeOrigin: false } },
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts'],
  },
});

// SPDX-License-Identifier: AGPL-3.0-or-later
// Builds the desktop window's page that asks for a server (connect.html)
// beside the web client. A build of its own: as a second entry of the
// client's build it would share chunks with it, and the service worker keeps
// only the files index.html names, so the client would not start offline.

import { join } from 'node:path';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { distDir } from '../dist-dir.ts';
import { bundledPackages } from '../bundled-packages.ts';
import { type Plugin, build } from 'vite';

export const connectPage = (target: string[]): Plugin => ({
  name: 'connect-page',
  apply: 'build',
  async closeBundle() {
    const root = join(import.meta.dirname, '../..');
    await build({
      configFile: false,
      root,
      logLevel: 'warn',
      publicDir: false,
      plugins: [svelte(), bundledPackages('connect')],
      build: {
        outDir: distDir,
        emptyOutDir: false,
        target,
        modulePreload: false,
        assetsInlineLimit: 0,
        rollupOptions: { input: join(root, 'connect.html') },
      },
    });
  },
});

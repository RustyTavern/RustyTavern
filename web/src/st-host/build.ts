// SPDX-License-Identifier: AGPL-3.0-or-later
// Builds what an island loads into dist/st-host, beside the web client: the
// host, its style, and one stand-in per SillyTavern module. Their names are
// fixed, because extensions import them by path.

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { type Plugin, build } from 'vite';
import { distDir } from '../dist-dir.ts';
import { bundledPackages } from '../bundled-packages.ts';
import { MODULES, standIn } from './modules.ts';

export const stHost = (target: string[]): Plugin => ({
  name: 'st-host',
  apply: 'build',
  async closeBundle() {
    const src = import.meta.dirname;
    await build({
      configFile: false,
      logLevel: 'warn',
      publicDir: false,
      plugins: [
        bundledPackages('st-host'),
        {
          name: 'st-host-stand-ins',
          generateBundle() {
            const emit = (fileName: string, source: string) => this.emitFile({ type: 'asset', fileName, source });
            emit('host.css', readFileSync(join(src, 'host.css'), 'utf8'));
            for (const [path, names] of Object.entries(MODULES)) emit(path, standIn(path, names));
          },
        },
      ],
      build: {
        outDir: join(distDir, 'st-host'),
        emptyOutDir: true,
        target,
        modulePreload: false,
        lib: { entry: join(src, 'host.ts'), formats: ['es'], fileName: () => 'host.js' },
      },
    });
  },
});

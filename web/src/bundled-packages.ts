// SPDX-License-Identifier: AGPL-3.0-or-later
// Records which packages a build put into its files, for the license texts
// that go with downloads (#1325). The lock file cannot say: Svelte is a dev
// dependency and still ships, and a library that no file uses does not.
// scripts/licenses.mjs reads what each build wrote and removes the folder.

import { mkdirSync, writeFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import type { Plugin } from 'vite';
import { distDir } from './dist-dir.ts';

const web = join(import.meta.dirname, '..');

// The package folder of a module, relative to the web folder: the last
// node_modules/<name> (or <@scope>/<name>) in its path. Vite, Rolldown and the
// compiler add helpers as modules with no path.
export function packageOf(id: string): string | undefined {
  const helper = /^\0(vite|rolldown)\//.exec(id);
  if (helper) return `node_modules/${helper[1]}`;
  // The compiler's helpers come from @oxc-project/runtime, which is not in the
  // lock file: Rolldown carries it. They are Babel's, under their own
  // copyright, so the text is kept in scripts/licenses/.
  const inlined = /^\0(@[^+/]+)\+([^@/]+)@([^/]+)\//.exec(id);
  if (inlined) return `virtual/${inlined[1]}/${inlined[2]}@${inlined[3]}`;
  const path = id.split('?')[0]!.replaceAll('\\', '/');
  const at = path.lastIndexOf('/node_modules/');
  if (at < 0) return undefined;
  const [first, second] = path.slice(at + '/node_modules/'.length).split('/');
  if (!first) return undefined;
  const name = first.startsWith('@') && second ? `${first}/${second}` : first;
  return relative(web, join(path.slice(0, at), 'node_modules', name)).replaceAll('\\', '/');
}

export const bundledPackages = (build: string): Plugin => ({
  name: `bundled-packages-${build}`,
  apply: 'build',
  writeBundle(_options, bundle) {
    const found = new Set<string>();
    for (const file of Object.values(bundle)) {
      if (file.type !== 'chunk') continue;
      for (const id of Object.keys(file.modules)) {
        const pkg = packageOf(id);
        if (pkg) found.add(pkg);
      }
    }
    const dir = join(distDir, '.bundled');
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, `${build}.json`), JSON.stringify([...found].sort()));
  },
});

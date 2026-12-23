// SPDX-License-Identifier: AGPL-3.0-or-later
// Reads an extension from the files the user picked: a folder, or the files
// themselves where a browser cannot pick folders. The server checks what the
// manifest says; this only finds the two files.

import { t } from '../i18n/index.svelte';

export interface Package {
  manifest: Record<string, unknown>;
  code: string;
}

/** Path below the picked folder, or just the name for picked files. */
const pathOf = (f: File) => f.webkitRelativePath || f.name;

/** Joins a path from the manifest to its folder: `./dist/main.js` is `dist/main.js`. */
function resolve(folder: string, file: string): string {
  return (
    folder +
    file
      .split('/')
      .filter((x) => x !== '' && x !== '.')
      .join('/')
  );
}

export async function readPackage(files: File[]): Promise<Package> {
  // The one nearest the top: a folder can hold examples with their own.
  const depth = (f: File) => pathOf(f).split('/').length;
  const found = files.filter((f) => f.name === 'manifest.json').sort((a, b) => depth(a) - depth(b))[0];
  if (!found) throw new Error(t('extensions.install.noManifest'));
  let manifest: unknown;
  try {
    manifest = JSON.parse(await found.text());
  } catch (e) {
    throw new Error(t('extensions.install.badManifest', { error: e instanceof Error ? e.message : String(e) }));
  }
  // Anything but an object goes on to the server, which says what is wrong.
  const m = (typeof manifest === 'object' && manifest !== null ? manifest : {}) as Record<string, unknown>;
  const main = typeof m.main === 'string' ? m.main : '';
  const folder = pathOf(found).slice(0, -'manifest.json'.length);
  const picked = !found.webkitRelativePath;
  const wanted = picked ? (main.split('/').pop() ?? '') : resolve(folder, main);
  const module = files.find((f) => pathOf(f) === wanted);
  if (!module) throw new Error(t('extensions.install.noModule', { file: main || 'main' }));
  return { manifest: m, code: await module.text() };
}

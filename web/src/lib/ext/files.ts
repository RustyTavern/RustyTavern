// SPDX-License-Identifier: AGPL-3.0-or-later
// Reads an extension from the files the user picked: a folder, or the files
// themselves where a browser cannot pick folders. The server checks what the
// manifest says; this only finds the files it names.

import { t } from '../i18n/index.svelte';

export interface Package {
  manifest: Record<string, unknown>;
  /** Empty for one that only runs in the server. */
  code: string;
  /** The WASM file for the server, as base64. */
  server?: string;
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

async function base64(f: File): Promise<string> {
  const bytes = new Uint8Array(await f.arrayBuffer());
  const parts: string[] = [];
  // In parts: a function takes only so many arguments.
  for (let i = 0; i < bytes.length; i += 0x8000) parts.push(String.fromCharCode(...bytes.subarray(i, i + 0x8000)));
  return btoa(parts.join(''));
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
  const folder = pathOf(found).slice(0, -'manifest.json'.length);
  const picked = !found.webkitRelativePath;
  /** The file a manifest field names; undefined when the field is not there. */
  const named = (value: unknown): File | undefined => {
    if (typeof value !== 'string' || !value) return undefined;
    const wanted = picked ? (value.split('/').pop() ?? '') : resolve(folder, value);
    const file = files.find((f) => pathOf(f) === wanted);
    if (!file) throw new Error(t('extensions.install.noModule', { file: value }));
    return file;
  };
  const main = named(m.main);
  const server = named((m.server as { file?: unknown } | null | undefined)?.file);
  return { manifest: m, code: main ? await main.text() : '', ...(server ? { server: await base64(server) } : {}) };
}

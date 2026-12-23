// SPDX-License-Identifier: AGPL-3.0-or-later

// Installs UI extensions over the API, for tests that are not about the
// settings page.

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Api } from './api.ts';

export interface TestExtension {
  manifest: Record<string, unknown>;
  code: string;
  /** The WASM file for the server, as base64. */
  server?: string;
}

export function extension(id: string, code: string, more: Record<string, unknown> = {}): TestExtension {
  return { manifest: { id, name: id, version: '1.0.0', sdk: '^0.1', main: 'main.js', ...more }, code };
}

/** The sample extensions in the SDK. */
const examples = join(import.meta.dirname, '..', '..', 'sdk', 'ui', 'examples');
export const sampleDir = join(examples, 'word-count');
export function sample(name = 'word-count'): TestExtension {
  const dir = join(examples, name);
  return { manifest: JSON.parse(readFileSync(join(dir, 'manifest.json'), 'utf8')), code: readFileSync(join(dir, 'main.js'), 'utf8') };
}

/** The sample with a part in the server. */
export const clockDir = join(import.meta.dirname, '..', '..', 'sdk', 'server', 'examples', 'story-clock');

/**
 * An extension with only a server part: the guest of the Rust tests. In a
 * hook it does what the value under the hook's name in its storage says.
 */
export function serverGuest(id: string, more: Record<string, unknown> = {}): TestExtension {
  const wasm = readFileSync(join(import.meta.dirname, '..', '..', 'crates', 'rt-ext', 'tests', 'guest', 'guest.wasm'));
  return { manifest: { id, name: id, version: '1.0.0', sdk: '^0.1.1', server: { file: 'guest.wasm' }, ...more }, code: '', server: wasm.toString('base64') };
}

export async function find(api: Api, id: string): Promise<any> {
  return (await api.get<any[]>('/api/extensions')).find((e) => e.id === id);
}

export async function install(api: Api, e: TestExtension): Promise<any> {
  const old = await find(api, String(e.manifest.id));
  return api.post('/api/extensions', { ...e, base_rev: old?.rev ?? 0 });
}

/** Turns it on with everything it needs, or off. */
export async function enable(api: Api, id: string, enabled = true): Promise<any> {
  const e = await find(api, id);
  return api.post(`/api/extensions/${id}/enabled`, { enabled, granted: e.needs, base_rev: e.user_rev });
}

export async function trust(api: Api, id: string): Promise<any> {
  const e = await find(api, id);
  return api.post(`/api/extensions/${id}/trusted`, { trusted: true, base_rev: e.rev });
}

export async function uninstall(api: Api, id: string): Promise<void> {
  const e = await find(api, id);
  if (e) await api.post(`/api/extensions/${id}/uninstall`, { base_rev: e.rev });
}

/** The same files as a browser's file picker hands them over. */
export function files(e: TestExtension) {
  return [
    { name: 'manifest.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(e.manifest)) },
    { name: 'main.js', mimeType: 'text/javascript', buffer: Buffer.from(e.code) },
  ];
}

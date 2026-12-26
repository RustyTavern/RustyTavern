// SPDX-License-Identifier: AGPL-3.0-or-later

// The three SillyTavern extensions that RustyTavern runs (EXT-07). Their
// files are not in this repository: tests download them at the pinned
// commits and hand them to the server, which checks every hash.

import { type Server, createServer } from 'node:http';
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import type { Api } from './api.ts';
import { enable } from './extensions.ts';

const GITHUB = 'https://raw.githubusercontent.com';
/** Downloads are kept between runs. The path holds the commit, so they never go stale. */
const CACHE = join(tmpdir(), 'rt-e2e-st-extensions');

/** Path of every pinned file on GitHub, from the server's own list. */
function pinned(): string[] {
  const list = readFileSync(join(import.meta.dirname, '../../crates/rt-ext/src/st.rs'), 'utf8');
  return list.split(/\bid: "/).slice(1).flatMap((e) => {
    const [repo, commit] = [/\brepo: "([^"]+)"/.exec(e)?.[1], /\bcommit: "([0-9a-f]{40})"/.exec(e)?.[1]];
    if (!repo || !commit) return [];
    return [...e.matchAll(/"([^"]+)",\s*"[0-9a-f]{64}"/g)].map((m) => `/${repo}/${commit}/${m[1]}`);
  });
}

/** GitHub sometimes answers 5xx or drops the connection, so a failed download is tried again. */
async function download(path: string): Promise<Buffer> {
  const tries = 6;
  for (let n = 1; ; n++) {
    try {
      const res = await fetch(`${GITHUB}${path}`, { signal: AbortSignal.timeout(20_000) });
      if (res.ok) return Buffer.from(await res.arrayBuffer());
      // A 4xx will not change on a second try.
      if (res.status < 500 && res.status !== 429) throw Object.assign(new Error(`${path}: ${res.status}`), { final: true });
      throw new Error(`${path}: ${res.status}`);
    } catch (e) {
      if (n >= tries || (e as { final?: boolean }).final) throw e;
      // Seen in CI output, so a failed run says why GitHub did not answer.
      console.warn(`st-extensions mirror: try ${n} of ${tries} failed for ${path}: ${e}`);
      await new Promise((ok) => setTimeout(ok, 1000 * 2 ** (n - 1)));
    }
  }
}

async function file(path: string): Promise<Buffer> {
  const kept = join(CACHE, path);
  if (existsSync(kept)) return readFileSync(kept);
  const body = await download(path);
  mkdirSync(dirname(kept), { recursive: true });
  // Spec files run side by side, so nobody may see half a file.
  const part = `${kept}.${process.pid}`;
  writeFileSync(part, body);
  renameSync(part, kept);
  return body;
}

export interface Mirror {
  url: string;
  /** Answers with this instead of a file whose path ends so. */
  swap(end: string, body: string | null): void;
  close(): void;
}

/** Time for a `beforeAll` that starts the mirror: every try of a download, and its server. */
export const MIRROR_TIMEOUT = 200_000;

/**
 * Stands in for GitHub. Start the server with `RT_ST_EXTENSION_SOURCE` set to
 * its `url`. Every file is here before this resolves, so no test waits for
 * GitHub. Give the hook that calls it `MIRROR_TIMEOUT`.
 */
export async function startMirror(): Promise<Mirror> {
  let swapped: [string, string] | null = null;
  const files = pinned();
  await Promise.all(files.map(file));
  const server: Server = createServer((req, res) => {
    // Only what is pinned, whatever is asked for.
    const path = files.find((f) => f === req.url);
    if (!path) return void res.writeHead(404).end();
    if (swapped && path.endsWith(swapped[0])) return void res.writeHead(200).end(swapped[1]);
    file(path).then(
      (body) => res.writeHead(200).end(body),
      (e) => res.writeHead(502).end(String(e)),
    );
  });
  await new Promise<void>((ok) => server.listen(0, '127.0.0.1', ok));
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
    swap: (end, body) => (swapped = body === null ? null : [end, body]),
    close: () => void server.close(),
  };
}

export async function allow(api: Api, enabled = true): Promise<void> {
  const { rev } = await api.get<any>('/api/st-extensions');
  await api.post('/api/st-extensions/enabled', { enabled, base_rev: rev });
}

/** Installs one and turns it on for the user. */
export async function installSt(api: Api, id: string): Promise<void> {
  await api.post(`/api/st-extensions/${id}/install`, { base_rev: 0 });
  await enable(api, id);
}

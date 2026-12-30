// SPDX-License-Identifier: AGPL-3.0-or-later

// Presses every button (#1107). lib/walker.ts finds them; this file seeds
// the data and lists the few that are left alone.

import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { type Server as HttpServer, createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { join } from 'node:path';
import { devices, expect, test } from '@playwright/test';
import { clockDir, sample } from '../lib/extensions.ts';
import { seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { MIRROR_TIMEOUT, type Mirror, startMirror } from '../lib/stExtensions.ts';
import { type LeftOut, walk } from '../lib/walker.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

/** Buttons that are not pressed, each with why. */
const LEFT_OUT: LeftOut[] = [
  { name: /^(Find on Chub|Search Chub for each card)$/, reason: 'asks chub.ai, which a test must not reach' },
];

let model: FakeModel;
let catalog: HttpServer;
let mirror: Mirror;
/** What keeps the server from the real catalog and from GitHub. */
let sites: Record<string, string>;

/** A catalog on this machine with the two samples of the SDK in it. */
async function startCatalog(): Promise<HttpServer> {
  const sha256 = (data: string | Buffer) => createHash('sha256').update(data).digest('hex');
  const files = new Map<string, string | Buffer>();
  const clock = {
    manifest: JSON.parse(readFileSync(join(clockDir, 'manifest.json'), 'utf8')),
    code: readFileSync(join(clockDir, 'main.js'), 'utf8'),
    server: readFileSync(join(clockDir, 'server.wasm')),
  };
  const extensions = [{ ...sample(), server: undefined }, clock].map((e) => {
    const id = String(e.manifest.id);
    files.set(`/${id}.js`, e.code);
    const entry = { manifest: e.manifest, module: `${id}.js`, sha256: sha256(e.code) };
    if (!e.server) return entry;
    files.set(`/${id}.wasm`, e.server);
    return { ...entry, server: `${id}.wasm`, server_sha256: sha256(e.server) };
  });
  files.set('/index.json', JSON.stringify({ format: 1, extensions }));
  const site = createServer((req, res) => {
    const file = files.get(req.url ?? '');
    res.writeHead(file === undefined ? 404 : 200).end(file);
  });
  await new Promise<void>((ok) => site.listen(0, '127.0.0.1', ok));
  return site;
}

// The walk opens a page for every press. A trace or a screenshot of each
// would take longer than the walk; the report names the presses instead.
test.use({ trace: 'off', screenshot: 'off' });

test.beforeAll(async () => {
  test.setTimeout(MIRROR_TIMEOUT);
  catalog = await startCatalog();
  mirror = await startMirror();
  sites = {
    RT_EXTENSION_CATALOG: `http://127.0.0.1:${(catalog.address() as AddressInfo).port}/index.json`,
    RT_ST_EXTENSION_SOURCE: mirror.url,
  };
  model = await startFakeModel({ kind: 'kobold', reply: 'The lantern flickers twice. Then the door opens.' });
});

test.afterAll(async () => {
  await model?.close();
  catalog?.close();
  mirror?.close();
  cleanScratch();
});

test('every button can be pressed without breaking the page', async ({ browser }, info) => {
  test.setTimeout(15 * 60_000);
  const env = await seededServer('walk', { cards: 4, chats: 3 }, { env: sites });
  const api = env.api;
  const connection = await api.addConnection(model.url);
  await api.setUserSetting('connection', connection.id ?? connection.connection?.id);
  // Something for the pages that are empty otherwise.
  const characters = (await api.get('/api/characters')).characters;
  await api.post('/api/chats/group', { character_ids: [characters[0].id, characters[1].id], title: 'Both' });
  await api.post('/api/lorebooks', { name: 'Harbor' });
  await api.post('/api/personas', { name: 'Ash', description: 'Ash is a sailor.' });
  await api.post('/api/tags', { name: 'sea' });
  const gone = await api.post('/api/chats', { character_id: characters[3].id, title: 'Gone' });
  const listed = (await api.get('/api/chats/index')).chats.find((c: any) => c.title === 'Gone');
  await api.post('/api/chats/trash', { chats: [{ id: listed.id, base_rev: listed.rev }] });
  expect(gone).toBeTruthy();
  await env.server.stop();

  const result = await walk({
    browser,
    context: { ...devices['Desktop Chrome'], viewport: { width: 1280, height: 800 } },
    pristine: env.dataDir,
    server: { env: sites },
    leftOut: LEFT_OUT,
  });
  writeFileSync(info.outputPath('walk.json'), JSON.stringify(result, null, 2));
  console.log(`Pressed ${result.pressed.length} buttons, ${result.lost.length} not found again, ${result.left.length} left out.`);

  const report = result.failures.map((f) => `"${f.button}" (${f.path.join(' > ')}): ${f.problem}`);
  expect(report).toEqual([]);
  // A walk that stops at the front page proves nothing.
  // About 1,100 today. Raise or lower these with the app, not to get green.
  expect(result.pressed.length).toBeGreaterThan(900);
  expect(result.lost.length, `buttons seen once and not reached again:\n${result.lost.join('\n')}`).toBeLessThanOrEqual(20);
});

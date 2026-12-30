// SPDX-License-Identifier: AGPL-3.0-or-later

// Presses every button (#1107). lib/walker.ts finds them; this file seeds
// the data and lists the few that are left alone.

import { writeFileSync } from 'node:fs';
import { devices, expect, test } from '@playwright/test';
import { seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type LeftOut, walk } from '../lib/walker.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

/** Buttons that are not pressed, each with why. */
const LEFT_OUT: LeftOut[] = [
  { name: /^(Find on Chub|Search Chub for each card)$/, reason: 'asks chub.ai, which a test must not reach' },
];

/** A server that cannot reach the internet: a button must not call a real site from a test. */
const OFFLINE = { HTTP_PROXY: 'http://127.0.0.1:9', HTTPS_PROXY: 'http://127.0.0.1:9', NO_PROXY: '127.0.0.1,localhost' };

let model: FakeModel;

// The walk opens a page for every press. A trace or a screenshot of each
// would take longer than the walk; the report names the presses instead.
test.use({ trace: 'off', screenshot: 'off' });

test.beforeAll(async () => {
  model = await startFakeModel({ kind: 'kobold', reply: 'The lantern flickers twice. Then the door opens.' });
});

test.afterAll(async () => {
  await model?.close();
  cleanScratch();
});

test('every button can be pressed without breaking the page', async ({ browser }, info) => {
  test.setTimeout(20 * 60_000);
  const env = await seededServer('walk', { cards: 4, chats: 3 }, { env: OFFLINE });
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
    server: { env: OFFLINE },
    leftOut: LEFT_OUT,
  });
  writeFileSync(info.outputPath('walk.json'), JSON.stringify(result, null, 2));
  console.log(`Pressed ${result.pressed.length} buttons, ${result.lost.length} not found again, ${result.left.length} left out.`);

  const report = result.failures.map((f) => `"${f.button}" (${f.path.join(' > ')}): ${f.problem}`);
  expect(report).toEqual([]);
  // A walk that stops at the front page proves nothing.
  expect(result.pressed.length).toBeGreaterThan(200);
});

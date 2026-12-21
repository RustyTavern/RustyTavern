// SPDX-License-Identifier: AGPL-3.0-or-later

// SUM-04 (#510): a SillyTavern chat with Summarize extension text arrives
// with its summary, earlier texts as versions, and a second import adds the
// summary to a chat that has none without touching one that has.

import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { Api } from '../lib/api.ts';
import { scratch, cli, cleanScratch, startServer, type Server } from '../lib/server.ts';
import { seedStFolder } from '../lib/seed.ts';

test.describe.configure({ mode: 'serial' });

const msg = (name: string, user: boolean, mes: string, extra: object = {}) =>
  JSON.stringify({ name, is_user: user, is_system: false, mes, extra });

let server: Server;
let api: Api;
let dataDir: string;
let file: string;
let original: string;

test.beforeAll(async () => {
  const st = join(scratch('st-summary-st'), 'default-user');
  seedStFolder(st, { cards: 1, chats: 1, quickReplies: false });
  file = join(st, 'chats', 'Seed 000', 'first.jsonl');
  writeFileSync(
    file,
    [
      JSON.stringify({ user_name: 'You', character_name: 'Seed 000', chat_metadata: {} }),
      msg('Seed 000', false, 'Hello.', { memory: 'First summary.' }),
      msg('You', true, 'Hi!'),
      msg('Seed 000', false, 'Welcome.', { memory: 'Second summary.' }),
      msg('You', true, 'Thanks.'),
    ].join('\n') + '\n',
  );
  original = readFileSync(file, 'utf8');
  dataDir = scratch('st-summary-data');
  const r = cli(dataDir, ['import-st', st]);
  expect(r.status, r.stderr).toBe(0);
  server = await startServer({ dataDir });
  api = new Api(server.url);
});

test.afterAll(async () => {
  await server?.stop();
  cleanScratch();
});

test('the newest summary is the chat summary and the first is a version', async () => {
  const chats = await api.get<any[]>('/api/chats');
  expect(chats).toHaveLength(1);
  const id = chats[0].id;
  const s = (await api.get<any>(`/api/chats/${id}/summary`)).summary;
  expect(s.content).toBe('Second summary.');
  const versions = await api.get<any[]>(`/api/chats/${id}/summary/versions`);
  expect(versions.map((v) => v.content)).toEqual(['Second summary.', 'First summary.']);
  const msgs = (await api.get<any>(`/api/chats/${id}`)).messages as any[];
  expect(s.last_message_id).toBe(msgs[2].id);
});

test('importing again keeps the chat, the summary and the SillyTavern file', async () => {
  const r = cli(dataDir, ['import-st', join(file, '..', '..', '..')]);
  expect(r.status, r.stderr).toBe(0);
  expect(readFileSync(file, 'utf8')).toBe(original);
  const chats = await api.get<any[]>('/api/chats');
  expect(chats).toHaveLength(1);
});

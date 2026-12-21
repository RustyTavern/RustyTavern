// SPDX-License-Identifier: AGPL-3.0-or-later

// The chat summary (SUM-01, #486): a summary saved through the API stands
// in for the messages it covers in the next request to the model.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('summary', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'The gate creaks open.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

test('the next request leaves out the messages a summary covers', async () => {
  const api = env.api;
  const [chat] = await api.get<any[]>('/api/chats');
  const view = await api.get<any>(`/api/chats/${chat.id}`);
  const texts = view.messages.map((m: any) => m.parts.map((p: any) => p.content).join(''));
  expect(texts.slice(0, 4)).toEqual(['Hello, I am Seed 000.', 'Message 1 to Seed 000.', 'two', 'Message 3 to Seed 000.']);
  const covered = view.messages[3].id;

  const saved = await api.post<any>(`/api/chats/${chat.id}/summary`, {
    base_rev: 0,
    content: 'The traveler asked twice to pass.',
    last_message_id: covered,
  });
  expect(saved.rev).toBe(1);
  expect((await api.get<any>(`/api/chats/${chat.id}/summary`)).summary.content).toBe('The traveler asked twice to pass.');

  await api.post(`/api/chats/${chat.id}/messages`, { text: 'Is it open now?' });
  const gen = await api.post<any>(`/api/chats/${chat.id}/generate`, { kind: 'new' });
  await expect
    .poll(async () => (await api.get<any>(`/api/generations/${gen.id ?? gen.generation?.id}`)).status)
    .toBe('done');

  const sent = model.requests.at(-1);
  const prompt: string = sent.prompt;
  expect(prompt).toContain('The traveler asked twice to pass.');
  expect(prompt).toContain('Is it open now?');
  expect(prompt).not.toContain('Message 1 to Seed 000.');
  expect(prompt).not.toContain('Message 3 to Seed 000.');
});

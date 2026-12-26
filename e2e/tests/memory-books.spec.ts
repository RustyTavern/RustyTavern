// SPDX-License-Identifier: AGPL-3.0-or-later

// Memory books (MEM-01, #86) over the API: what the model gets with a memory
// that is always on, one that waits for a keyword, and on another branch.
// A deleted memory shows in the trash page and comes back from there.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let chat: number;
let ids: number[];
let book: number;

test.beforeAll(async () => {
  env = await seededServer('memory-books', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'The gate creaks open.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  chat = (await env.api.get<any[]>('/api/chats'))[0].id;
  const view = await env.api.get<any>(`/api/chats/${chat}`);
  ids = view.messages.map((m: any) => m.id);
  book = (await env.api.post<any>('/api/memory/books', { name: 'Scenes', scope: `chat:${chat}` })).id;
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

/** Sends a message, waits for the reply, and gives the prompt the model got. */
async function promptAfter(text: string, parent_id?: number): Promise<string> {
  await env.api.post(`/api/chats/${chat}/messages`, { text, parent_id });
  const gen = await env.api.post<any>(`/api/chats/${chat}/generate`, { kind: 'new' });
  await expect
    .poll(async () => (await env.api.get<any>(`/api/generations/${gen.id ?? gen.generation?.id}`)).status)
    .toBe('done');
  return model.requests.at(-1).prompt;
}

test('an always-on memory goes to the model in place of its messages', async () => {
  await env.api.post(`/api/memory/books/${book}/memories`, {
    title: 'The gate',
    content: 'The traveler asked twice to pass.',
    ranges: [{ first: ids[1], last: ids[3] }],
  });
  const prompt = await promptAfter('Is it open now?');
  expect(prompt).toContain('The traveler asked twice to pass.');
  expect(prompt).toContain('Hello, I am Seed 000.');
  expect(prompt).toContain('Is it open now?');
  expect(prompt).not.toContain('Message 1 to Seed 000.');
  expect(prompt).not.toContain('Message 3 to Seed 000.');
});

test('a keyword memory waits for its word and hides nothing', async () => {
  const m = await env.api.post<any>(`/api/memory/books/${book}/memories`, {
    content: 'The lantern belongs to the ferryman.',
    mode: 'keyword',
    keywords: ['lantern'],
    ranges: [{ first: ids[0], last: ids[0] }],
  });
  expect(m.order).toBeGreaterThan(100);
  expect(await promptAfter('I wait.')).not.toContain('ferryman');
  const prompt = await promptAfter('I raise the lantern.');
  expect(prompt).toContain('The lantern belongs to the ferryman.');
  expect(prompt).toContain('Hello, I am Seed 000.');
});

test('a branch from before the scene gets the messages and not the memory', async () => {
  const prompt = await promptAfter('I turn back.', ids[1]);
  expect(prompt).toContain('Message 1 to Seed 000.');
  expect(prompt).toContain('I turn back.');
  expect(prompt).not.toContain('The traveler asked twice to pass.');
});

test('a deleted memory is in the trash and comes back from there', async ({ page }) => {
  const path = `/api/memory/books/${book}`;
  const m = (await env.api.get<any>(path)).memories[0];
  await env.api.post('/api/trash/delete', { kind: 'memory', id: m.id, base_rev: m.rev });
  expect((await env.api.get<any>(path)).memories).toHaveLength(1);

  await page.goto(env.server.url);
  // The chat's row has a "Move ... to trash" button, so the name must be exact.
  await expect(page.getByRole('button', { name: 'Move first to trash' })).toBeVisible();
  await page.getByRole('button', { name: 'Trash', exact: true }).click();
  const row = page.getByRole('listitem').filter({ hasText: 'The gate (Scenes)' });
  await expect(row).toContainText('memory');
  await row.getByRole('button', { name: /restore/i }).click();
  await expect(row).toHaveCount(0);
  expect((await env.api.get<any>(path)).memories).toHaveLength(2);
});

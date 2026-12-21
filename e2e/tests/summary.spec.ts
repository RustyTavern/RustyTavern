// SPDX-License-Identifier: AGPL-3.0-or-later

// The chat summary (SUM-01, #486): a summary saved through the API stands
// in for the messages it covers in the next request to the model. A summary
// job (SUM-02, #487) shows in the queue, can be stopped, and leaves a draft
// that is saved only when accepted.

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

test('a summary job shows in the queue, can be stopped, and is saved only when accepted', async ({ page }) => {
  const api = env.api;
  const [chat] = await api.get<any[]>('/api/chats');
  const base = (await api.get<any>(`/api/chats/${chat.id}/summary`)).summary.rev;

  // Slow enough to be seen in the queue.
  model.setReply('They argued at the gate for a long while and nobody gave way.');
  model.setDelay(400);
  const job = await api.post<any>(`/api/chats/${chat.id}/summary/generate`, { base_rev: base });
  expect(job.kind).toBe('summary');
  await page.goto(env.server.url);
  await page.getByRole('button', { name: /^Queue/ }).first().click();
  const row = page.locator('.queue li').filter({ hasText: 'Chat summary' });
  await expect(row).toBeVisible();
  await expect.poll(async () => (await api.get<any>(`/api/generations/${job.id}`)).output).not.toBe('');
  await row.getByRole('button', { name: 'Stop' }).click();
  await expect(row).toHaveCount(0);
  const stopped = (await api.get<any>(`/api/chats/${chat.id}/summary/draft`)).generation;
  expect(stopped.status).toBe('cancelled');
  expect(stopped.draft).toBe('open');
  await api.post(`/api/chats/${chat.id}/summary/draft/discard`, { generation_id: job.id });
  expect((await api.get<any>(`/api/chats/${chat.id}/summary`)).summary.rev).toBe(base);

  model.setReply('The gate opened after the traveler paid.');
  model.setDelay(1);
  const again = await api.post<any>(`/api/chats/${chat.id}/summary/generate`, { base_rev: base });
  await expect
    .poll(async () => (await api.get<any>(`/api/generations/${again.id}`)).draft)
    .toBe('open');
  const prompt: string = model.requests.at(-1).prompt;
  expect(prompt).toContain('Summary so far:\nThe traveler asked twice to pass.');
  expect(prompt).toContain('Is it open now?');
  const saved = await api.post<any>(`/api/chats/${chat.id}/summary/draft/accept`, { generation_id: again.id, base_rev: base });
  expect(saved.rev).toBe(base + 1);
  expect(saved.source).toBe('generated');
  expect(saved.content).toBe('The gate opened after the traveler paid.');
  const head = (await api.get<any>(`/api/chats/${chat.id}`)).head_message_id;
  expect(saved.last_message_id).toBe(head);
});

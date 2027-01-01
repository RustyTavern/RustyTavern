// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #1165: a memory whose messages were all deleted belongs where they
// were. A copy of the chat that ends long before that does not get it.

import { expect, test, type Page } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let model: FakeModel;

const ANSWER = 'Title: The gate\nKeywords: gate\nMemory:\nThey opened the gate.';

test.beforeAll(async () => {
  env = await seededServer('copy-early-memory', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: ANSWER, delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const row = (page: Page, text: string) => page.locator('article.msg').filter({ has: page.getByText(text, { exact: true }) }).filter({ visible: true });
const panel = (page: Page) => page.getByRole('dialog', { name: 'Memories' });

/** A chat of five messages with a memory of the last two, which were deleted before it was saved. */
async function chatWithMemory(): Promise<number> {
  const character = (await env.api.get('/api/characters')).characters[0].id;
  const chat = (await env.api.post('/api/chats', { character_id: character })).chat_id as number;
  for (const text of ['alpha', 'bravo', 'charlie', 'delta', 'echo']) await env.api.post(`/api/chats/${chat}/messages`, { text });
  const { messages } = await env.api.get(`/api/chats/${chat}`);
  const last = messages.slice(-2);
  const job = await env.api.post(`/api/chats/${chat}/memory/drafts`, { range: { first: last[0].id, last: last[1].id }, book_id: null });
  await expect.poll(async () => (await env.api.get(`/api/generations/${job.id}`)).status).toBe('done');
  await env.api.post(`/api/chats/${chat}/messages/delete`, { op_id: opId(), items: last.map((m: any) => ({ id: m.id, base_rev: m.rev })) });
  const saved = await env.api.post(`/api/memory/drafts/${job.id}/save`, { title: 'The gate', content: 'They opened the gate.', changed_ok: true });
  expect(saved.memory.ranges).toEqual([]);
  return chat;
}

async function open(page: Page, chat: number) {
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await expect(row(page, 'charlie')).toBeVisible();
}

/** Copies the open chat up to a message. The copy opens in a tab of its own. */
async function copyUpTo(page: Page, text: string): Promise<number> {
  await row(page, text).getByRole('button', { name: 'Message actions' }).click();
  const answer = page.waitForResponse((r) => r.url().endsWith('/duplicate'));
  await row(page, text).getByRole('button', { name: 'Copy chat up to here' }).click();
  const copy = (await (await answer).json()).chat_id as number;
  await expect(page.getByRole('tab', { name: '(copy)', selected: true })).toBeVisible();
  return copy;
}

async function openMemories(page: Page) {
  await page.getByRole('button', { name: 'Chat menu' }).filter({ visible: true }).click();
  await page.getByRole('menuitem', { name: 'Memories…' }).click();
  await expect(panel(page)).toBeVisible();
}

scenario('a copy up to an early message does not get a memory of later deleted ones', async ({ page }) => {
  await Given('a chat with a memory of its last two messages, both deleted', async () => open(page, await chatWithMemory()));

  const copy = await When('the chat is copied up to its first message', () => copyUpTo(page, 'alpha'));

  await Then('the copy ends there', async () => {
    await expect(row(page, 'alpha')).toBeVisible();
    await expect(row(page, 'bravo')).toHaveCount(0);
  });
  await And('it does not have the memory', async () => {
    const books = await env.api.get<any[]>(`/api/chats/${copy}/memory`);
    expect(books.flatMap((b) => b.memories)).toEqual([]);
    await openMemories(page);
    await expect(panel(page).getByRole('button', { name: 'The gate', exact: true })).toHaveCount(0);
  });
});

scenario('a copy up to the message before the deleted ones gets their memory', async ({ page }) => {
  await Given('a chat with a memory of its last two messages, both deleted', async () => open(page, await chatWithMemory()));

  await When('the chat is copied up to the last one that is left', () => copyUpTo(page, 'charlie'));

  await Then('the copy has the memory', async () => {
    await expect(row(page, 'charlie')).toBeVisible();
    await openMemories(page);
    await expect(panel(page).getByRole('button', { name: 'The gate', exact: true })).toBeVisible();
  });
});

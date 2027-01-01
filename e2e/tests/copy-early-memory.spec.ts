// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #1165: a memory whose messages were all deleted belongs where they
// were. A copy of the chat that ends long before that does not get it.
// Issue #1238: nor a combined memory made from it, also when that covers an
// early message. What it was made from is used instead.
// Issue #1255: also when the one of the deleted messages is gone for good.
// Issue #1260: or in the trash, two tiers down or before a copy was copied.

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

/** A chat of five messages with a memory of the last `read`. The last `gone` were deleted before it was saved. */
async function chatWithMemory(read = 2, restore = false, gone = 2): Promise<number> {
  const character = (await env.api.get('/api/characters')).characters[0].id;
  const chat = (await env.api.post('/api/chats', { character_id: character })).chat_id as number;
  for (const text of ['alpha', 'bravo', 'charlie', 'delta', 'echo']) await env.api.post(`/api/chats/${chat}/messages`, { text });
  const { messages } = await env.api.get(`/api/chats/${chat}`);
  const last = messages.slice(-gone);
  const job = await env.api.post(`/api/chats/${chat}/memory/drafts`, { range: { first: messages.at(-read).id, last: last.at(-1).id }, book_id: null });
  await expect.poll(async () => (await env.api.get(`/api/generations/${job.id}`)).status).toBe('done');
  await env.api.post(`/api/chats/${chat}/messages/delete`, { op_id: opId(), items: last.map((m: any) => ({ id: m.id, base_rev: m.rev })) });
  const saved = await env.api.post(`/api/memory/drafts/${job.id}/save`, { title: 'The gate', content: 'They opened the gate.', changed_ok: true });
  expect(saved.memory.ranges).toHaveLength(read > gone ? 1 : 0);
  if (restore) {
    await env.api.post(`/api/chats/${chat}/messages/restore`, { op_id: opId(), ids: last.map((m: any) => m.id) });
    await env.api.post(`/api/chats/${chat}/head`, { op_id: opId(), message_id: last.at(-1).id });
  }
  return chat;
}

/** The same chat, with that memory and one of `alpha` combined into one. */
async function chatWithCombined(...of: Parameters<typeof chatWithMemory>): Promise<number> {
  const chat = await chatWithMemory(...of);
  const [{ book, memories }] = await env.api.get<any[]>(`/api/chats/${chat}/memory`);
  const { messages } = await env.api.get(`/api/chats/${chat}`);
  const alpha = messages[1]; // After the greeting.
  const early = await env.api.post(`/api/memory/books/${book.id}/memories`, { title: 'The road', content: 'They walked.', ranges: [{ first: alpha.id, last: alpha.id }] });
  const job = await env.api.post(`/api/chats/${chat}/memory/combine`, { op_id: opId(), book_id: book.id, memories: [early.id, memories[0].id] });
  await expect.poll(async () => (await env.api.get(`/api/generations/${job.id}`)).status).toBe('done');
  const saved = await env.api.post(`/api/memory/drafts/${job.id}/save`, { title: 'The way in', content: 'They walked and opened the gate.' });
  expect(saved.memory.ranges).toEqual([{ first: alpha.id, last: alpha.id }]);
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

scenario('a copy up to an early message uses what a combined memory of later deleted ones was made from', async ({ page }) => {
  await Given('a chat with a memory of its first message combined with one of its deleted last two', async () => open(page, await chatWithCombined()));

  const copy = await When('the chat is copied up to its second message', () => copyUpTo(page, 'bravo'));

  await Then('the copy has the memory of the first message, turned on', async () => {
    const books = await env.api.get<any[]>(`/api/chats/${copy}/memory`);
    expect(books.flatMap((b) => b.memories).map((m: any) => [m.title, m.enabled])).toEqual([['The road', true]]);
  });
  await And('the panel lists that one and not the combined one', async () => {
    await openMemories(page);
    await expect(panel(page).getByRole('button', { name: 'The road', exact: true })).toBeVisible();
    await expect(panel(page).getByRole('button', { name: 'The way in', exact: true })).toHaveCount(0);
  });
});

scenario('a copy up to the end of a memory gets it when messages it read after that were deleted and restored', async ({ page }) => {
  await Given('a chat with a memory of its last three messages, saved after the last two were deleted, which are back', async () => open(page, await chatWithMemory(3, true)));

  await When('the chat is copied up to the message the memory covers', () => copyUpTo(page, 'charlie'));

  await Then('the copy has the memory', async () => {
    await openMemories(page);
    await expect(panel(page).getByRole('button', { name: 'The gate', exact: true })).toBeVisible();
  });
});

const memoriesOf = async (chat: number) => (await env.api.get<any[]>(`/api/chats/${chat}/memory`)).flatMap((b) => b.memories);

async function trash(chat: number, title: string): Promise<number> {
  const m = (await memoriesOf(chat)).find((m: any) => m.title === title);
  await env.api.post('/api/trash/delete', { op_id: opId(), kind: 'memory', id: m.id, base_rev: m.rev });
  return m.id;
}

/**
 * A memory of `alpha` combined with one of all messages, which were deleted
 * before that one was saved and are back. Then it is in the trash.
 */
async function chatWithTrashedSource(): Promise<{ chat: number; gate: number }> {
  const chat = await chatWithCombined(5, true, 5);
  return { chat, gate: await trash(chat, 'The gate') };
}

/** And then it is deleted for good. */
async function chatWithPurgedSource(): Promise<number> {
  const { chat, gate } = await chatWithTrashedSource();
  await env.api.post('/api/trash/purge', { op_id: opId(), kind: 'memory', id: gate });
  return chat;
}

/** The combined memory is part of another one, and in the trash with its source. */
async function chatWithTwoTiersInTheTrash(): Promise<number> {
  const chat = await chatWithCombined(5, true, 5);
  const [{ book, memories }] = await env.api.get<any[]>(`/api/chats/${chat}/memory`);
  const inn = await env.api.post(`/api/memory/books/${book.id}/memories`, { title: 'The inn', content: 'They slept.' });
  const way = memories.find((m: any) => m.title === 'The way in');
  const job = await env.api.post(`/api/chats/${chat}/memory/combine`, { op_id: opId(), book_id: book.id, memories: [way.id, inn.id] });
  await expect.poll(async () => (await env.api.get(`/api/generations/${job.id}`)).status).toBe('done');
  await env.api.post(`/api/memory/drafts/${job.id}/save`, { title: 'The journey', content: 'They walked, slept and opened the gate.' });
  const top = await trash(chat, 'The journey');
  await trash(chat, 'The way in');
  await trash(chat, 'The gate');
  await env.api.post('/api/trash/restore', { op_id: opId(), kind: 'memory', id: top });
  return chat;
}

scenario('a copy up to an early message gets nothing later when a source of a combined memory was deleted for good', async ({ page }) => {
  await Given('a chat with a combined memory whose source that tells of every message was deleted for good', async () => open(page, await chatWithPurgedSource()));

  const copy = await When('the chat is copied up to its first message', () => copyUpTo(page, 'alpha'));

  await Then('the copy has the memory of the first message, turned on, and not the combined one', async () => {
    const books = await env.api.get<any[]>(`/api/chats/${copy}/memory`);
    expect(books.flatMap((b) => b.memories).map((m: any) => [m.title, m.enabled])).toEqual([['The road', true]]);
  });
  await And('it ends at that message', async () => {
    await expect(row(page, 'alpha')).toBeVisible();
    await expect(row(page, 'bravo')).toHaveCount(0);
  });
});

scenario('a copy up to an early message gets nothing later when sources two tiers down are in the trash', async ({ page }) => {
  await Given('a chat with a memory combined twice, whose sources that tell of every message are in the trash', async () => open(page, await chatWithTwoTiersInTheTrash()));

  const copy = await When('the chat is copied up to its first message', () => copyUpTo(page, 'alpha'));

  await Then('the copy has the memories that belong there, and not the combined one', async () => {
    expect((await memoriesOf(copy)).map((m: any) => [m.title, m.enabled]).sort()).toEqual([['The inn', true], ['The road', true]]);
  });
  await And('it ends at that message', async () => {
    await expect(row(page, 'alpha')).toBeVisible();
    await expect(row(page, 'bravo')).toHaveCount(0);
  });
});

scenario('an early copy of a copy gets nothing later when a source was in the trash', async ({ page }) => {
  await Given('a copy of a chat with a combined memory whose source that tells of every message is in the trash', async () => {
    const { chat } = await chatWithTrashedSource();
    await open(page, (await env.api.post(`/api/chats/${chat}/duplicate`, {})).chat_id);
  });

  const copy = await When('the copy is copied up to its first message', () => copyUpTo(page, 'alpha'));

  await Then('the new copy has the memory of the first message, turned on, and not the combined one', async () => {
    expect((await memoriesOf(copy)).map((m: any) => [m.title, m.enabled])).toEqual([['The road', true]]);
  });
  await And('it ends at that message', async () => {
    await expect(row(page, 'alpha')).toBeVisible();
    await expect(row(page, 'bravo')).toHaveCount(0);
  });
});

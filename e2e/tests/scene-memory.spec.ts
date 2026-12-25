// SPDX-License-Identifier: AGPL-3.0-or-later

// Memories the model writes from selected messages (MEM-02, #87): select,
// pick a book, change the draft and save it, and what the next prompt then
// holds. Also a draft that waits while nobody looks, messages that changed
// meanwhile, and the settings. Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let character: number;

const ANSWER = 'Title: The gate\nKeywords: gate, guard\nMemory:\nThey talked the guard into opening the gate.';

test.beforeAll(async () => {
  env = await seededServer('scene-memory', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: ANSWER, delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  character = (await env.api.get<any>('/api/characters')).characters[0].id;
});

test.beforeEach(() => model.setReply(ANSWER));

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const WORDS = ['alpha', 'bravo', 'charlie', 'delta', 'echo'];

/** A chat with five messages after the greeting. */
async function newChat(title: string): Promise<number> {
  const id = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
  for (const w of WORDS) await env.api.post(`/api/chats/${id}/messages`, { text: `${w} ${title}` });
  return id;
}

async function open(page: Page, id: number, title: string) {
  // The address of a chat counts when the page loads, not when only its end changes.
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${id}`);
  await expect(page.getByText(`echo ${title}`, { exact: true })).toBeVisible();
}

const row = (page: Page, text: string) => page.locator('article.msg').filter({ has: page.getByText(text, { exact: true }) });
const panel = (page: Page) => page.getByRole('dialog', { name: 'Memories' });
const draft = (page: Page) => panel(page).getByRole('region', { name: 'Memory draft' });
const books = (chat: number) => env.api.get<any[]>(`/api/chats/${chat}/memory`);
const drafts = (chat: number) => env.api.get<any[]>(`/api/chats/${chat}/memory/drafts`);
const messages = async (chat: number) => (await env.api.get<any>(`/api/chats/${chat}`)).messages as any[];
const lastPrompt = () => JSON.stringify(model.requests[model.requests.length - 1]);

/** What is typed is written to the browser's own database a moment later. Leaving in that same moment would lose it. */
async function kept(page: Page, text: string) {
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          new Promise<string>((resolve) => {
            const db = indexedDB.open('rustytavern');
            db.onsuccess = () => {
              const all = db.result.transaction('drafts').objectStore('drafts').getAll();
              all.onsuccess = () => (db.result.close(), resolve(JSON.stringify(all.result)));
            };
          }),
      ),
    )
    .toContain(text);
}

async function select(page: Page, title: string, first: string, ...more: string[]) {
  await row(page, `${first} ${title}`).getByRole('button', { name: 'Message actions' }).click();
  await row(page, `${first} ${title}`).getByRole('button', { name: 'Select messages' }).click();
  for (const w of more) await row(page, `${w} ${title}`).getByRole('checkbox').click();
  await page.getByRole('toolbar', { name: 'Selected messages' }).getByRole('button', { name: 'Make a memory' }).click();
  return page.getByRole('dialog', { name: 'Make a memory' });
}

/** Has the model write a memory of bravo to delta, from outside the page. */
async function writeOne(chat: number): Promise<number> {
  const all = await messages(chat);
  const g = await env.api.post<any>(`/api/chats/${chat}/memory/drafts`, { range: { first: all[2].id, last: all[4].id }, book_id: null });
  await expect.poll(async () => (await env.api.get<any>(`/api/generations/${g.id}`)).status).toBe('done');
  return g.id;
}

test('select messages, change the draft, save it, and the next prompt has it in their place', { tag: '@phone' }, async ({ page }) => {
  const title = 'flow';
  const chat = await newChat(title);
  await open(page, chat, title);
  const ask = await select(page, title, 'bravo', 'delta');
  await expect(ask.getByTestId('memory-range')).toHaveText('Messages 3 to 5');
  await expect(ask).toContainText('The messages between the ones you selected are included.');
  await expect(ask.getByRole('combobox', { name: 'In book' })).toContainText('This chat’s own book');
  await ask.getByRole('button', { name: 'Write memory' }).click();

  await expect(draft(page)).toContainText('Draft to review');
  const read = lastPrompt();
  for (const w of ['bravo', 'charlie', 'delta']) expect(read).toContain(`${w} ${title}`);
  for (const w of ['alpha', 'echo']) expect(read).not.toContain(`${w} ${title}`);
  await expect(draft(page).getByRole('textbox', { name: 'Title' })).toHaveValue('The gate');
  await expect(draft(page).getByRole('textbox', { name: 'Keywords, one per line' })).toHaveValue('gate\nguard');
  await draft(page).getByRole('textbox', { name: 'Memory text' }).fill('They bribed the guard.');
  // Nothing is stored before saving, not even the book.
  expect(await books(chat)).toEqual([]);
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page)).toHaveCount(0);
  await expect(panel(page).getByRole('button', { name: 'The gate', exact: true })).toBeVisible();
  await expect(panel(page)).toContainText('Messages 3 to 5');
  const all = await messages(chat);
  expect((await books(chat))[0].memories).toMatchObject([
    { title: 'The gate', content: 'They bribed the guard.', keywords: ['gate', 'guard'], mode: 'always', source: 'manual', ranges: [{ first: all[2].id, last: all[4].id }] },
  ]);

  model.setReply('A reply.');
  const g = await env.api.post<any>(`/api/chats/${chat}/generate`, { kind: 'new' });
  await expect.poll(async () => (await env.api.get<any>(`/api/generations/${g.id ?? g.generation?.id}`)).status).toBe('done');
  const next = lastPrompt();
  for (const said of ['They bribed the guard.', `alpha ${title}`, `echo ${title}`]) expect(next).toContain(said);
  for (const w of ['bravo', 'charlie', 'delta']) expect(next).not.toContain(`${w} ${title}`);
});

test('a draft nobody looks at says so, and keeps what was typed when the page closes', { tag: '@phone' }, async ({ page }) => {
  const title = 'waits';
  const chat = await newChat(title);
  await open(page, chat, title);
  const id = await writeOne(chat);
  const toast = page.locator('.toast', { hasText: 'Memory draft ready in' });
  await toast.getByRole('button', { name: 'Review' }).click();
  await expect(toast).toHaveCount(0);
  await draft(page).getByRole('textbox', { name: 'Title' }).fill('My title');
  await panel(page).getByRole('button', { name: 'Close memories' }).click();
  await kept(page, 'My title');

  await open(page, chat, title);
  const notice = page.getByTestId('memory-notice');
  await expect(notice).toContainText('A memory draft is waiting for your review.');
  await expect(page.getByRole('button', { name: 'Chat menu, a memory draft is waiting for review' })).toBeVisible();
  await notice.getByRole('button', { name: 'Open memories' }).click();
  await expect(draft(page).getByRole('textbox', { name: 'Title' })).toHaveValue('My title');

  // Dealt with from somewhere else.
  await env.api.post(`/api/memory/drafts/${id}/discard`, { op_id: crypto.randomUUID() });
  await expect(draft(page)).toHaveCount(0);
  await panel(page).getByRole('button', { name: 'Close memories' }).click();
  await expect(page.getByRole('button', { name: 'Chat menu', exact: true })).toBeVisible();
  await expect(notice).toHaveCount(0);
});

test('messages that changed or are covered already are asked about before saving', { tag: '@phone' }, async ({ page }) => {
  const title = 'asks';
  const chat = await newChat(title);
  const all = await messages(chat);
  const own = await env.api.post<any>('/api/memory/books', { name: 'Scenes', scope: `chat:${chat}` });
  await env.api.post('/api/memory/books', { name: 'Theirs', scope: `character:${character}` });
  await env.api.post(`/api/memory/books/${own.id}/memories`, { title: 'Before', content: 'Earlier.', ranges: [{ first: all[1].id, last: all[2].id }] });
  await writeOne(chat);
  await env.api.post(`/api/messages/${all[3].id}/edit`, { op_id: crypto.randomUUID(), base_rev: all[3].rev, text: `charlie changed ${title}` });
  await open(page, chat, title);
  await page.getByTestId('memory-notice').getByRole('button', { name: 'Open memories' }).click();
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page).getByRole('alert')).toContainText('The messages changed after the model read them.');
  await expect(draft(page).getByRole('alert')).toContainText('Another memory in this book covers some of these messages: Before');

  // Written again, it is about the messages as they are now.
  model.setReply(ANSWER.replace('The gate', 'Second'));
  await draft(page).getByRole('button', { name: 'Write again' }).click();
  await expect(draft(page).getByRole('textbox', { name: 'Title' })).toHaveValue('Second');
  expect(lastPrompt()).toContain(`charlie changed ${title}`);
  expect(await drafts(chat)).toHaveLength(1);
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page).getByRole('alert')).not.toContainText('The messages changed');
  await expect(draft(page).getByRole('alert')).toContainText('Before');
  // Another book has none that covers them.
  await choose(draft(page).getByRole('combobox', { name: 'In book' }), 'Theirs');
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page)).toHaveCount(0);
  const theirs = (await books(chat)).find((b) => b.book.name === 'Theirs');
  expect(theirs.memories).toMatchObject([{ title: 'Second', source: 'generated' }]);
});

test('messages that do not fit are refused, and the settings shape what is asked', { tag: '@phone' }, async ({ page }) => {
  const title = 'limits';
  const chat = await newChat(title);
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await page.getByRole('button', { name: 'Memory books' }).filter({ visible: true }).first().click();
  await page.getByText('Memories written by the model').click();
  const prompt = page.getByRole('textbox', { name: 'Memory prompt' });
  await prompt.fill('Write it as a sea shanty.');
  await prompt.blur();
  await expect.poll(async () => (await env.api.get<any>('/api/settings?scope=user')).entries.memory_prompt?.value).toBe('Write it as a sea shanty.');

  await open(page, chat, title);
  // Many tokens in few lines: rows far off screen are not drawn, so they can't be selected.
  const long = '語'.repeat(240);
  await env.api.post(`/api/chats/${chat}/messages`, { text: `long ${title}` });
  for (let i = 0; i < 3; i++) await env.api.post(`/api/chats/${chat}/messages`, { text: long });
  await env.api.post(`/api/chats/${chat}/messages`, { text: `end ${title}` });
  const rev = (await env.api.get<any>(`/api/settings?scope=chat:${chat}`)).entries.context_length?.rev ?? 0;
  await env.api.post('/api/settings', { changes: [{ scope: `chat:${chat}`, key: 'context_length', value: 1000, base_rev: rev }] });
  const sent = model.requests.length;
  const all = await messages(chat);
  await expect(page.getByText(`end ${title}`, { exact: true })).toBeVisible();
  const ask = await select(page, title, 'end', 'long');
  await expect(ask.getByTestId('memory-range')).toHaveText(`Messages ${all.length - 4} to ${all.length}`);
  await ask.getByRole('button', { name: 'Write memory' }).click();
  await expect(ask.getByRole('alert')).toContainText(/only the first \d fit/);
  expect(model.requests.length).toBe(sent);
  await ask.getByRole('button', { name: 'Cancel' }).click();

  // The selection is still there, so it can be made shorter.
  await row(page, `long ${title}`).getByRole('checkbox').click();
  await page.getByRole('toolbar', { name: 'Selected messages' }).getByRole('button', { name: 'Make a memory' }).click();
  await ask.getByRole('button', { name: 'Write memory' }).click();
  await expect(draft(page)).toContainText('Draft to review');
  expect(lastPrompt()).toContain('Write it as a sea shanty.');
});

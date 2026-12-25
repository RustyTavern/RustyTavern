// SPDX-License-Identifier: AGPL-3.0-or-later

// Facts and relationships of a character (MEM-08, #93): find them in
// messages, accept one, dismiss one and see the next prompt; one that
// changed meanwhile; and by hand: add, edit, delete, restore, and move to
// the character. Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let character: number;
let name: string;

const FOUND = JSON.stringify([
  { do: 'add', kind: 'fact', text: 'is afraid of deep water', message: 1 },
  { do: 'add', kind: 'relationship', with: 'Rin', text: 'owes her a key', message: 2 },
]);

test.beforeAll(async () => {
  env = await seededServer('memory-facts', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: FOUND, delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  ({ id: character, name } = (await env.api.get<any>('/api/characters')).characters[0]);
});

test.beforeEach(() => model.setReply(FOUND));

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const newChat = async () => (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
const row = (page: Page, text: string) => page.locator('article.msg').filter({ has: page.getByText(text, { exact: true }) });
const panel = (page: Page) => page.getByRole('dialog', { name: 'Memories' });
const review = (page: Page) => panel(page).getByRole('region', { name: 'Facts to review' });
const item = (page: Page, text: string) => panel(page).getByRole('listitem').filter({ has: page.getByRole('button', { name: text, exact: true }) });
const prompt = async (chat: number) => (await env.api.post<any>(`/api/chats/${chat}/prompt`, { kind: 'new' })).prompt as string;
const books = (chat: number) => env.api.get<any[]>(`/api/chats/${chat}/memory`);

async function open(page: Page, chat: number, last: string) {
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await expect(page.getByText(last, { exact: true })).toBeVisible();
}

async function openPanel(page: Page) {
  await page.getByRole('button', { name: /^Chat menu/ }).click();
  await page.getByRole('menuitem', { name: 'Memories…' }).click();
  await expect(panel(page)).toBeVisible();
}

/** Selects both messages and has the model look for facts in them. */
async function find(page: Page) {
  await row(page, 'The lake is black.').getByRole('button', { name: 'Message actions' }).click();
  await row(page, 'The lake is black.').getByRole('button', { name: 'Select messages' }).click();
  await row(page, 'Rin has the key.').getByRole('checkbox').click();
  await page.getByRole('toolbar', { name: 'Selected messages' }).getByRole('button', { name: 'Find facts' }).click();
  const dialog = page.getByRole('dialog', { name: 'Find facts' });
  await expect(dialog).toContainText(name);
  await dialog.getByRole('button', { name: 'Find facts' }).click();
  await expect(review(page)).toContainText(`Facts found about ${name}`);
}

test('find facts, accept one, dismiss one, and check the prompt', { tag: '@phone' }, async ({ page }, info) => {
  const chat = await newChat();
  for (const text of ['The lake is black.', 'Rin has the key.']) await env.api.post(`/api/chats/${chat}/messages`, { text });
  await open(page, chat, 'Rin has the key.');
  await find(page);
  await expect(review(page)).toContainText('Message 2');
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/review-${info.project.name}.png` });
  expect(await books(chat)).toEqual([]);
  expect(await prompt(chat)).not.toContain('afraid');

  await review(page).getByRole('button', { name: 'Accept: is afraid of deep water' }).click();
  await expect(review(page).getByText('Accepted', { exact: true })).toBeVisible();
  await review(page).getByRole('button', { name: 'Dismiss: Rin: owes her a key' }).click();
  await expect(review(page)).toHaveCount(0);
  await expect(item(page, 'is afraid of deep water')).toContainText('Message 2');
  const text = await prompt(chat);
  expect(text).toContain(`Facts about ${name}, and how they stand with others:\n- is afraid of deep water`);
  expect(text).not.toContain('owes her a key');

  // Another chat with them does not know it, until it is moved to them.
  const other = await newChat();
  expect(await prompt(other)).not.toContain('afraid');
  await item(page, 'is afraid of deep water').getByRole('button', { name: 'is afraid of deep water', exact: true }).click();
  await item(page, 'is afraid of deep water').getByRole('button', { name: `Use in every chat with ${name}` }).click();
  await expect(page.locator('.toast', { hasText: `Moved to the memory book of ${name}.` })).toBeVisible();
  expect(await prompt(other)).toContain('is afraid of deep water');
  await page.locator('.toast').getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => prompt(other)).not.toContain('afraid');
  expect(await prompt(chat)).toContain('is afraid of deep water');
});

test('add, edit, delete and restore by hand', { tag: '@phone' }, async ({ page }, info) => {
  const chat = await newChat();
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'Hello there.' });
  await env.api.post('/api/memory/books', { name: 'Notes', scope: `chat:${chat}` });
  await open(page, chat, 'Hello there.');
  await openPanel(page);
  const add = panel(page).getByRole('button', { name: 'Add a fact to Notes' });
  await add.click();
  await panel(page).getByRole('textbox', { name: 'One sentence' }).fill('limps');
  await panel(page).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(item(page, 'limps')).toContainText(name);
  await add.click();
  await choose(panel(page).getByRole('combobox', { name: 'Kind' }), 'Relationship');
  await panel(page).getByRole('textbox', { name: 'One sentence' }).fill('trusts her');
  await expect(panel(page).getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await panel(page).getByRole('textbox', { name: 'With' }).fill('Rin');
  await panel(page).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(panel(page).getByRole('list', { name: 'Relationships' })).toContainText('Rin: trusts her');
  await expect(panel(page).getByRole('list', { name: 'Facts' })).not.toContainText('trusts');
  expect(await prompt(chat)).toContain('- limps\n- Rin: trusts her');
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/book-${info.project.name}.png` });

  const limps = item(page, 'limps');
  await limps.getByRole('button', { name: 'limps', exact: true }).click();
  await limps.getByRole('textbox', { name: 'One sentence' }).fill('walks well again');
  await panel(page).getByRole('button', { name: 'Save', exact: true }).click();
  const walks = item(page, 'walks well again');
  await expect(walks).toBeVisible();
  expect(await prompt(chat)).not.toContain('limps');
  await walks.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(walks).toHaveCount(0);
  expect(await prompt(chat)).not.toContain('walks well');
  await page.locator('.toast').getByRole('button', { name: 'Undo' }).click();
  await expect(walks).toBeVisible();
  await walks.getByRole('checkbox', { name: 'Use walks well again' }).click();
  await expect.poll(() => prompt(chat)).not.toContain('walks well');
});

test('a suggestion about a fact that changed meanwhile cannot be accepted', async ({ page }) => {
  const chat = await newChat();
  for (const text of ['The lake is black.', 'Rin has the key.']) await env.api.post(`/api/chats/${chat}/messages`, { text });
  const book = (await env.api.post<any>('/api/memory/books', { name: 'Notes', scope: `chat:${chat}` })).id;
  const fact = await env.api.post<any>(`/api/memory/books/${book}/memories`, { kind: 'fact', character_id: character, content: 'swims badly' });
  model.setReply(JSON.stringify([{ do: 'change', note: 1, text: 'swims well', message: 2 }]));
  await open(page, chat, 'Rin has the key.');
  await find(page);
  await expect(review(page).locator('del')).toHaveText('badly');
  const accept = review(page).getByRole('button', { name: 'Accept: swims well' });
  await expect(accept).toBeEnabled();
  await env.api.post(`/api/memory/entries/${fact.id}/update`, { base_rev: fact.rev, content: 'sinks' });
  await accept.click();
  await expect(review(page)).toContainText('changed, moved or deleted after the model read it');
  await expect(accept).toBeDisabled();
  expect((await env.api.get<any>(`/api/memory/entries/${fact.id}`)).content).toBe('sinks');
  await review(page).getByRole('button', { name: 'Dismiss: swims well' }).click();
  await expect(review(page)).toHaveCount(0);
});

test('a fact that a suggestion changed ends there, and can be used again', { tag: '@phone' }, async ({ page }, info) => {
  const chat = await newChat();
  const ids: number[] = [];
  for (const text of ['The lake is black.', 'Rin has the key.']) ids.push((await env.api.post<any>(`/api/chats/${chat}/messages`, { text })).message.id);
  const book = (await env.api.post<any>('/api/memory/books', { name: 'Notes', scope: `chat:${chat}` })).id;
  await env.api.post<any>(`/api/memory/books/${book}/memories`, { kind: 'fact', character_id: character, content: 'swims badly' });
  model.setReply(JSON.stringify([{ do: 'change', note: 1, text: 'swims well', message: 2 }]));
  await open(page, chat, 'Rin has the key.');
  await find(page);
  await review(page).getByRole('button', { name: 'Accept: swims well' }).click();
  const old = item(page, 'swims badly');
  await expect(old).toContainText('Ended at message 3');
  await expect(item(page, 'swims well')).toContainText('Message 3');
  await expect(item(page, 'swims well')).not.toContainText('Ended');
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/ended-${info.project.name}.png` });
  let text = await prompt(chat);
  expect(text).toContain('swims well');
  expect(text).not.toContain('swims badly');

  // Where the story never came to that message, nothing changed.
  const copy = (await env.api.post<any>(`/api/chats/${chat}/duplicate`, { upto: ids[0] })).chat_id;
  text = await prompt(copy);
  expect(text).toContain('swims badly');
  expect(text).not.toContain('swims well');

  await old.getByRole('button', { name: 'swims badly', exact: true }).click();
  const everywhere = old.getByRole('button', { name: `Use in every chat with ${name}` });
  await expect(old.getByRole('button', { name: 'Use it again' })).toBeVisible();
  await expect(everywhere).toHaveCount(0);
  await old.getByRole('button', { name: 'Use it again' }).click();
  await expect(old).not.toContainText('Ended');
  await expect(everywhere).toBeVisible();
  expect(await prompt(chat)).toContain('swims badly');
});

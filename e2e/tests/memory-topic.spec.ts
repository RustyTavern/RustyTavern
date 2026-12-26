// SPDX-License-Identifier: AGPL-3.0-or-later

// Entries about a topic (MEM-06, #91): make one in the Memories panel, add a
// scene, update it, see the changes and the version list. Also an update
// with nothing new, one that finds nothing, and one that was overtaken.
// Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let character: number;

const FIRST = 'They swore an oath at the gate.';
const SECOND = 'They broke an oath at the gate.';

test.beforeAll(async () => {
  env = await seededServer('memory-topic', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: FIRST, delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
  character = (await env.api.get<any>('/api/characters')).characters[0].id;
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const panel = (page: Page) => page.getByRole('dialog', { name: 'Memories' });
const draft = (page: Page) => panel(page).getByRole('region', { name: 'Memory draft' });
const lastPrompt = () => JSON.stringify(model.requests[model.requests.length - 1]);
const row = (page: Page) => panel(page).getByRole('listitem').filter({ has: page.getByRole('button', { name: 'The oath', exact: true }) });

/** A chat with one scene memory, and its Memories panel open. */
async function open(page: Page) {
  const chat = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'We stand at the gate.' });
  const book = (await env.api.post<any>('/api/memory/books', { name: 'Scenes', scope: `chat:${chat}` })).id as number;
  const add = (title: string, ranges: { first: number; last: number }[] = []) => env.api.post<any>(`/api/memory/books/${book}/memories`, { title, content: `${title} happened.`, ranges });
  await add('The gate');
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await expect(page.getByText('We stand at the gate.', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Memories…' }).click();
  await expect(panel(page)).toBeVisible();
  return { chat, add };
}

async function write(page: Page, reply: string) {
  model.setReply(reply);
  await panel(page).getByRole('button', { name: 'New topic in Scenes' }).click();
  await panel(page).getByRole('textbox', { name: 'Topic' }).fill('The oath');
  await panel(page).getByRole('textbox', { name: 'Keywords' }).fill('oath');
  await panel(page).getByRole('button', { name: 'Write entry' }).click();
  await expect(draft(page)).toContainText('Draft to review');
}

async function make(page: Page) {
  await write(page, FIRST);
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page)).toHaveCount(0);
}

const update = (page: Page) => row(page).getByRole('button', { name: 'Update The oath' });

test('make a topic, add a scene, update it and go back a version', { tag: '@phone' }, async ({ page }) => {
  const { chat, add } = await open(page);
  await write(page, FIRST);
  await expect(draft(page)).toContainText('New topic: The oath · 1 memory read');
  expect(lastPrompt()).toContain('The gate happened.');
  await expect(draft(page).getByRole('textbox', { name: 'Memory text' })).toHaveValue(FIRST);
  await expect(draft(page).getByRole('combobox', { name: 'When it is in the prompt' })).toContainText('By keyword');
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page)).toHaveCount(0);
  await expect(row(page)).toContainText('Topic');
  await expect(row(page)).toContainText('By keyword');
  // The scene it was written from is still listed beside it.
  await expect(panel(page).getByRole('checkbox', { name: 'Use The gate' })).toBeChecked();

  const sent = model.requests.length;
  await update(page).click();
  await expect(page.locator('.toast', { hasText: 'Nothing new for "The oath"' })).toBeVisible();
  expect(model.requests.length).toBe(sent);

  await add('The betrayal');
  model.setReply(SECOND);
  await update(page).click();
  await expect(draft(page)).toContainText('Update of The oath · 1 memory read');
  const changes = draft(page).getByRole('group', { name: 'Changes to the entry' });
  await expect(changes.locator('del')).toHaveText('swore');
  await expect(changes.locator('ins')).toHaveText('broke');
  expect(lastPrompt()).toContain('The betrayal happened.');
  expect(lastPrompt()).toContain(FIRST);
  expect(lastPrompt()).not.toContain('The gate happened.');
  await expect(update(page)).toBeDisabled();
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page)).toHaveCount(0);

  await row(page).getByRole('button', { name: 'The oath', exact: true }).click();
  await expect(row(page).getByRole('textbox', { name: 'Memory text' })).toHaveValue(SECOND);
  await row(page).getByRole('button', { name: 'Versions' }).click();
  await expect(row(page).getByText('Version 2 ·')).toBeVisible();
  await row(page).getByRole('button', { name: 'Restore version 1' }).click();
  await expect(row(page).getByRole('textbox', { name: 'Memory text' })).toHaveValue(FIRST);

  // It goes in when somebody speaks of it.
  const { prompt } = await env.api.post<any>(`/api/chats/${chat}/prompt`, { kind: 'new' });
  expect(prompt).not.toContain(FIRST);
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'Remember the oath.' });
  expect((await env.api.post<any>(`/api/chats/${chat}/prompt`, { kind: 'new' })).prompt).toContain(FIRST);
});

test('an answer without the topic saves nothing', { tag: '@phone' }, async ({ page }) => {
  const { chat } = await open(page);
  await write(page, 'NOTHING');
  await expect(draft(page)).toContainText('says nothing about "The oath". Nothing is saved.');
  await expect(draft(page).getByRole('button', { name: 'Save memory' })).toHaveCount(0);
  await draft(page).getByRole('button', { name: 'Dismiss' }).click();
  await expect(draft(page)).toHaveCount(0);
  expect((await env.api.get<any[]>(`/api/chats/${chat}/memory`))[0].memories).toHaveLength(1);
});

test('an entry changed while its update waits is asked about first', async ({ page }) => {
  const { chat, add } = await open(page);
  await make(page);
  await add('The betrayal');
  model.setReply(SECOND);
  await update(page).click();
  await expect(draft(page)).toContainText('Draft to review');
  const entry = (await env.api.get<any[]>(`/api/chats/${chat}/memory`))[0].memories.find((m: any) => m.kind === 'topic');
  await env.api.post(`/api/memory/entries/${entry.id}/update`, { base_rev: entry.rev, content: 'My own words.' });
  await expect(draft(page).locator('del').first()).toContainText('My');
  await draft(page).getByRole('button', { name: 'Save memory' }).click();
  await expect(draft(page).getByRole('alert')).toContainText('The entry was changed after the model read it.');
  expect((await env.api.get<any>(`/api/memory/entries/${entry.id}`)).content).toBe('My own words.');
  await draft(page).getByRole('button', { name: 'Save anyway' }).click();
  await expect(draft(page)).toHaveCount(0);
  expect((await env.api.get<any>(`/api/memory/entries/${entry.id}`)).content).toBe(SECOND);
});

test('an update that finds nothing is not read again, and a change on another branch is named', async ({ page }) => {
  const { chat, add } = await open(page);
  const start = (await env.api.get<any>(`/api/chats/${chat}`)).head_message_id;
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'It rains.' });
  const end = (await env.api.get<any>(`/api/chats/${chat}`)).head_message_id;
  const rain = await add('The rain', [{ first: end, last: end }]);
  await make(page);

  await add('The meal');
  model.setReply('NOTHING');
  await update(page).click();
  await expect(draft(page)).toContainText('says nothing about "The oath"');
  await draft(page).getByRole('button', { name: 'Dismiss' }).click();
  await expect(draft(page)).toHaveCount(0);
  const sent = model.requests.length;
  await update(page).click();
  await expect(page.locator('.toast', { hasText: 'every scene memory in use here was read already' })).toBeVisible();

  await env.api.post(`/api/chats/${chat}/head`, { message_id: start, exact: true });
  await env.api.post(`/api/memory/entries/${rain.id}/update`, { base_rev: rain.rev, content: 'It stopped.' });
  await expect(row(page)).toContainText('Out of date');
  await update(page).click();
  await expect(page.locator('.toast', { hasText: 'What changed is on another branch of this chat' })).toBeVisible();
  expect(model.requests.length).toBe(sent);
});

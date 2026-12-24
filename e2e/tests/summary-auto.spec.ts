// SPDX-License-Identifier: AGPL-3.0-or-later

// Automatic summaries (MEM-03, #88): turned on in the summary panel, an
// update runs by itself after a reply once enough new messages arrived,
// waits as a draft, or saves without review when that is on.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('summary-auto', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'A reply.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function newChat(title: string): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const c = await env.api.post<any>('/api/chats', { character_id: character });
  const id = c.chat_id as number;
  await env.api.post(`/api/chats/${id}/messages`, { text: `start ${title}` });
  return id;
}

async function reply(id: number) {
  const gen = await env.api.post<any>(`/api/chats/${id}/generate`, { kind: 'new' });
  await expect.poll(async () => (await env.api.get<any>(`/api/generations/${gen.id ?? gen.generation?.id}`)).status).toBe('done');
}

async function open(page: Page, title: string) {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
  await expect(page.getByText(`start ${title}`, { exact: true })).toBeVisible();
}

function panel(page: Page) {
  return page.getByRole('dialog', { name: 'Chat summary' });
}

async function openPanel(page: Page) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  await expect(panel(page)).toBeVisible();
  await panel(page).getByText('Settings', { exact: true }).click();
}

test('every N messages: the update waits as a draft to accept', async ({ page }) => {
  const title = 'draft';
  const id = await newChat(title);
  await open(page, title);
  await openPanel(page);
  const every = panel(page).getByRole('spinbutton', { name: 'Update after this many new messages' });
  await every.fill('3');
  await every.blur();
  await expect
    .poll(async () => (await env.api.get<any>(`/api/settings?scope=chat:${id}`)).entries.summary_auto_every?.value)
    .toBe(3);

  // The panel stays open; the update appears in it once the reply is done.
  model.setReply('Rin set out at dawn.');
  await env.api.post(`/api/chats/${id}/messages`, { text: `more ${title}` });
  await reply(id);
  const draft = panel(page).getByRole('textbox', { name: 'Draft summary' });
  await expect(draft).toHaveValue('Rin set out at dawn.');
  const job = (await env.api.get<any>(`/api/chats/${id}/summary/draft`)).generation;
  expect(job.priority).toBeLessThan(0);
  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Summary text' })).toHaveValue('Rin set out at dawn.');
});

test('the newest messages can be left out of the summary', { tag: '@phone' }, async ({ page }) => {
  const title = 'recent';
  const id = await newChat(title);
  for (const w of ['one', 'two', 'three']) await env.api.post(`/api/chats/${id}/messages`, { text: `${w} ${title}` });
  const all = (await env.api.get<any>(`/api/chats/${id}`)).messages as any[];
  await open(page, title);
  await openPanel(page);
  const keep = panel(page).getByRole('spinbutton', { name: 'Newest messages to leave out of the summary' });
  await keep.fill('2');
  await keep.blur();
  await expect
    .poll(async () => (await env.api.get<any>(`/api/settings?scope=chat:${id}`)).entries.summary_keep_recent?.value)
    .toBe(2);
  model.setReply('It began.');
  await panel(page).getByRole('button', { name: 'Summarize' }).click();
  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByTestId('summary-reach')).toHaveText(`Covers messages 1 to ${all.length - 2}`);
  expect((await env.api.get<any>(`/api/chats/${id}/summary`)).summary.last_message_id).toBe(all.at(-3).id);
});

test('save without review: the summary updates by itself', async ({ page }) => {
  const title = 'autosave';
  const id = await newChat(title);
  await open(page, title);
  await openPanel(page);
  const every = panel(page).getByRole('spinbutton', { name: 'Update after this many new messages' });
  await every.fill('3');
  await every.blur();
  const save = panel(page).getByRole('checkbox', { name: 'Save updates without review' });
  await save.check();
  await expect
    .poll(async () => (await env.api.get<any>(`/api/settings?scope=chat:${id}`)).entries.summary_auto_save?.value)
    .toBe(true);

  model.setReply('They crossed the river.');
  await env.api.post(`/api/chats/${id}/messages`, { text: `more ${title}` });
  await reply(id);
  await expect(panel(page).getByRole('textbox', { name: 'Summary text' })).toHaveValue('They crossed the river.');
  const s = (await env.api.get<any>(`/api/chats/${id}/summary`)).summary;
  expect(s.source).toBe('generated');
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveCount(0);
});

test('with the panel closed, the chat says a draft is waiting', { tag: '@phone' }, async ({ page }) => {
  const title = 'notice';
  const id = await newChat(title);
  await env.api.post('/api/settings', { changes: [{ scope: `chat:${id}`, key: 'summary_auto_every', value: 3, base_rev: 0 }] });
  await open(page, title);
  const notice = page.getByTestId('summary-notice');
  await expect(notice).toHaveCount(0);

  model.setReply('Rin came home.');
  await env.api.post(`/api/chats/${id}/messages`, { text: `more ${title}` });
  await reply(id);
  await expect(notice).toContainText('A summary draft is waiting for your review.');
  await notice.getByRole('button', { name: 'Open summary' }).click();
  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Summary text' })).toHaveValue('Rin came home.');
  await panel(page).getByRole('button', { name: 'Close summary' }).click();
  await expect(notice).toHaveCount(0);
});

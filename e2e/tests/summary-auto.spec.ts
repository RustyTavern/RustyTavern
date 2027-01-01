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
  const every = panel(page).getByRole('spinbutton', { name: 'Update the summary after' });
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
  const keep = panel(page).getByRole('spinbutton', { name: 'Do not summarize the newest' });
  await keep.fill('2');
  await keep.blur();
  await expect
    .poll(async () => (await env.api.get<any>(`/api/settings?scope=chat:${id}`)).entries.summary_keep_recent?.value)
    .toBe(2);
  model.setReply('It began.');
  await panel(page).getByRole('button', { name: 'Summarize', exact: true }).click();
  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByTestId('summary-reach')).toHaveText(`Covers messages 1 to ${all.length - 2}`);
  expect((await env.api.get<any>(`/api/chats/${id}/summary`)).summary.last_message_id).toBe(all.at(-3).id);
});

test('save without review: the summary updates by itself', async ({ page }) => {
  const title = 'autosave';
  const id = await newChat(title);
  await open(page, title);
  await openPanel(page);
  const every = panel(page).getByRole('spinbutton', { name: 'Update the summary after' });
  await every.fill('3');
  await every.blur();
  const save = panel(page).getByRole('switch', { name: 'Save updates without review' });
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

test('save without review: an update the length limit cut off waits and says so', { tag: '@phone' }, async ({ page }) => {
  const title = 'cut off';
  const id = await newChat(title);
  const set = (key: string, value: unknown) => ({ scope: `chat:${id}`, key, value, base_rev: 0 });
  await env.api.post('/api/settings', {
    changes: [set('summary_auto_every', 3), set('summary_auto_save', true), set('summary_max_tokens', 4)],
  });
  await open(page, title);
  await openPanel(page);
  model.setReply('They crossed the river and then the bridge fell.');
  await env.api.post(`/api/chats/${id}/messages`, { text: `more ${title}` });
  await reply(id);
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveValue('They crossed the river');
  await expect(panel(page).getByTestId('summary-cut')).toContainText('reached the length limit');
  expect((await env.api.get<any>(`/api/chats/${id}/summary`)).summary).toBeNull();

  // A longer limit, and the whole text has no such notice.
  await env.api.post('/api/settings', { changes: [{ ...set('summary_max_tokens', 100), base_rev: 1 }] });
  await panel(page).getByRole('button', { name: 'Discard' }).click();
  await panel(page).getByRole('button', { name: 'Summarize', exact: true }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveValue('They crossed the river and then the bridge fell.');
  await expect(panel(page).getByTestId('summary-cut')).toHaveCount(0);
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
  // First the toast, then, once it is gone, the notice: never one over the other.
  const toast = page.locator('.toast', { hasText: 'Summary draft ready in' });
  await expect(toast).toBeVisible();
  await expect(notice).toHaveCount(0);
  await expect(notice).toContainText('A summary draft is waiting for your review.', { timeout: 12_000 });
  await expect(toast).toHaveCount(0);
  await notice.getByRole('button', { name: 'Open summary' }).click();
  await panel(page).getByRole('button', { name: 'Accept' }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Summary text' })).toHaveValue('Rin came home.');
  await panel(page).getByRole('button', { name: 'Close summary' }).click();
  await expect(notice).toHaveCount(0);
});

/** Turns on automatic updates and writes enough for one, from outside the page. */
async function draftFor(id: number, title: string, text: string) {
  const rev = (await env.api.get<any>(`/api/settings?scope=chat:${id}`)).entries.summary_auto_every?.rev ?? 0;
  await env.api.post('/api/settings', { changes: [{ scope: `chat:${id}`, key: 'summary_auto_every', value: 3, base_rev: rev }] });
  model.setReply(text);
  await env.api.post(`/api/chats/${id}/messages`, { text: `more ${title}` });
  await reply(id);
}

test('a toast opens the summary from another page, and a dot marks the way', { tag: '@phone' }, async ({ page }) => {
  const title = 'toast';
  const id = await newChat(title);
  const other = 'elsewhere';
  await newChat(other);
  // The other chat is on screen when the draft gets ready.
  await open(page, other);
  await draftFor(id, title, 'Rin found the key.');
  const toast = page.locator('.toast', { hasText: 'Summary draft ready in' });
  await expect(toast).toHaveCount(1);
  await toast.getByRole('button', { name: 'Review' }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toHaveValue('Rin found the key.');
  await expect(toast).toHaveCount(0);

  // Looking is not reviewing: the dot stays, also with the notice dismissed.
  await panel(page).getByRole('button', { name: 'Close summary' }).click();
  await expect(page.getByText(`start ${title}`, { exact: true })).toBeVisible();
  await page.getByTestId('summary-notice').getByRole('button', { name: 'Dismiss' }).click();
  await expect(page.getByTestId('summary-notice')).toHaveCount(0);
  const menu = page.getByRole('button', { name: 'Chat menu, a summary draft is waiting for review' });
  await expect(menu.getByTestId('summary-dot')).toBeVisible();
  await menu.click();
  await expect(page.getByRole('menuitem', { name: 'Summary… Draft to review' })).toBeVisible();

  // Dealt with from somewhere else.
  const job = (await env.api.get<any>(`/api/chats/${id}/summary/draft`)).generation;
  await env.api.post(`/api/chats/${id}/summary/draft/discard`, { op_id: crypto.randomUUID(), generation_id: job.id });
  await expect(page.getByTestId('summary-dot')).toHaveCount(0);
  await expect(page.getByRole('menuitem', { name: 'Summary…', exact: true })).toBeVisible();
});

test('the toast opens the summary in the tab of its chat when each chat has its own', async ({ page, context }) => {
  const title = 'own tab';
  const id = await newChat(title);
  const rev = (await env.api.get<any>('/api/settings?scope=user')).entries['ui.tab_mode']?.rev ?? 0;
  await env.api.post('/api/settings', { changes: [{ scope: 'user', key: 'ui.tab_mode', value: 'browser', base_rev: rev }] });
  try {
    await page.goto(env.server.url);
    await expect(page.locator('.list .row').first()).toBeVisible();
    await draftFor(id, title, 'Rin locked the door.');
    const opened = context.waitForEvent('page');
    await page.locator('.toast').getByRole('button', { name: 'Review' }).click();
    const tab = await opened;
    await expect(panel(tab).getByRole('textbox', { name: 'Draft summary' })).toHaveValue('Rin locked the door.');
    await expect(tab).toHaveURL(new RegExp(`#/chat/${id}$`));
    // The tab is open now: asking again reaches the same one.
    await panel(tab).getByRole('button', { name: 'Close summary' }).click();
    await tab.evaluate((n) => (location.hash = `#/chat/${n}/summary`), id);
    await expect(panel(tab)).toBeVisible();
  } finally {
    const now = (await env.api.get<any>('/api/settings?scope=user')).entries['ui.tab_mode'].rev;
    await env.api.post('/api/settings', { changes: [{ scope: 'user', key: 'ui.tab_mode', value: null, base_rev: now }] });
  }
});

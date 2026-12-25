// SPDX-License-Identifier: AGPL-3.0-or-later

// Summary settings for all chats (#875): set on the Summaries page, followed
// by every chat, overridden in one chat's Summary panel and cleared again.
// Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('summary-defaults', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'They met at the gate.', delayMs: 1 });
  const conn = await env.api.addConnection(model.url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

// The desktop and phone runs share the server.
test.beforeEach(async () => {
  for (const key of Object.keys(await entries('user'))) {
    if (key.startsWith('summary_') || key === 'history_keep_newest') await env.api.setUserSetting(key, null);
  }
});

const entries = async (scope: string) => (await env.api.get<any>(`/api/settings?scope=${scope}`)).entries as Record<string, { value: unknown }>;
const panel = (page: Page) => page.getByRole('dialog', { name: 'Chat summary' });
const marked = (page: Page) => page.locator('article.msg .tag[title="In the summary, so not sent to the model"]');

async function newChat(title: string): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const id = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
  for (const w of ['one', 'two', 'three', 'four']) await env.api.post(`/api/chats/${id}/messages`, { text: `${w} ${title}` });
  return id;
}

async function openChat(page: Page, id: number, title: string) {
  // The address of a chat counts when the page loads, not when only its end changes.
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${id}`);
  await expect(page.getByText(`four ${title}`, { exact: true })).toBeVisible();
}

async function openPanel(page: Page) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  await panel(page).getByText('Settings', { exact: true }).click();
}

async function openPage(page: Page) {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await page.getByRole('button', { name: 'Summaries…' }).click();
  await expect(page.getByRole('heading', { name: 'Summaries' })).toBeVisible();
}

test('a prompt for all chats is used, one chat overrides it, and clearing brings it back', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  const all = page.getByRole('textbox', { name: 'Summary prompt' });
  await all.fill('Write it for all chats.');
  await all.blur();
  await expect.poll(async () => (await entries('user')).summary_prompt?.value).toBe('Write it for all chats.');

  const id = await newChat('prompt');
  await openChat(page, id, 'prompt');
  await openPanel(page);
  const box = panel(page).getByRole('textbox', { name: 'Summary prompt' });
  const back = panel(page).getByRole('button', { name: 'Use the setting for all chats: Summary prompt' });
  await expect(box).toHaveValue('Write it for all chats.');
  await expect(back).toHaveCount(0);

  await box.fill('Write it for this chat.');
  await box.blur();
  await expect(back).toBeVisible();
  await panel(page).getByRole('button', { name: 'Summarize' }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toBeVisible();
  expect(model.requests.at(-1).prompt).toContain('Write it for this chat.');
  await panel(page).getByRole('button', { name: 'Discard' }).click();

  await back.click();
  await expect(box).toHaveValue('Write it for all chats.');
  await expect(box).toBeFocused();
  await expect(back).toHaveCount(0);
  expect((await entries(`chat:${id}`)).summary_prompt).toBeUndefined();
  await panel(page).getByRole('button', { name: 'Summarize' }).click();
  await expect(panel(page).getByRole('textbox', { name: 'Draft summary' })).toBeVisible();
  expect(model.requests.at(-1).prompt).toContain('Write it for all chats.');
});

test('an open chat follows a new number for all chats until it has its own', { tag: '@phone' }, async ({ page }) => {
  const id = await newChat('newest');
  const all = (await env.api.get<any>(`/api/chats/${id}`)).messages as any[];
  await env.api.post(`/api/chats/${id}/summary`, { base_rev: 0, content: 'Short.', last_message_id: all.at(-1).id });
  await openChat(page, id, 'newest');
  await expect(marked(page)).toHaveCount(all.length - 1);

  await env.api.setUserSetting('history_keep_newest', 3);
  await expect(marked(page)).toHaveCount(all.length - 3);

  await openPanel(page);
  const newest = panel(page).getByRole('spinbutton', { name: 'Newest messages to always send to the model' });
  await expect(newest).toHaveValue('3');
  await newest.fill('2');
  await newest.blur();
  await expect.poll(async () => (await entries(`chat:${id}`)).history_keep_newest?.value).toBe(2);
  await env.api.setUserSetting('history_keep_newest', 4);
  await expect(panel(page).getByText('Set for this chat only.')).toHaveCount(1);
  await expect(newest).toHaveValue('2');
  await panel(page).getByRole('button', { name: /^Use the setting for all chats: Newest messages to always/ }).click();
  await expect(newest).toHaveValue('4');
  await panel(page).getByRole('button', { name: 'Close summary' }).click();
  await expect(marked(page)).toHaveCount(all.length - 4);
});

test('a chat can turn off what is on for all chats', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  const every = page.getByRole('spinbutton', { name: 'Update after this many new messages' });
  await every.fill('50');
  await every.blur();
  await page.getByRole('checkbox', { name: 'Save updates without review' }).check();
  await expect.poll(async () => (await entries('user')).summary_auto_save?.value).toBe(true);
  expect((await entries('user')).summary_auto_every?.value).toBe(50);

  const id = await newChat('off');
  await openChat(page, id, 'off');
  await openPanel(page);
  const own = panel(page).getByRole('spinbutton', { name: 'Update after this many new messages' });
  const save = panel(page).getByRole('checkbox', { name: 'Save updates without review' });
  await expect(own).toHaveValue('50');
  await expect(save).toBeChecked();
  await own.fill('0');
  await own.blur();
  await save.click();
  await expect.poll(async () => (await entries(`chat:${id}`)).summary_auto_save?.value).toBe(false);
  expect((await entries(`chat:${id}`)).summary_auto_every?.value).toBe(0);
  await expect(save).not.toBeChecked();
  await expect(own).toHaveValue('0');
});

test('the page fits the screen width', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  expect(await page.locator('.summaries').evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});

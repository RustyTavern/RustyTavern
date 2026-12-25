// SPDX-License-Identifier: AGPL-3.0-or-later

// The order of the prompt's parts (PRM-18): parts are moved and switched off
// on Prompt, the model gets the prompt that way, and the page is saved
// as a preset that a chat picks.

import { expect, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { changeFor, openFold, openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

const SUMMARY = 'Rin crossed the river.';
const CARD = 'Synthetic test character Seed 000.';

let env: Env;
let model: FakeModel;
let chat: number;

test.beforeAll(async () => {
  env = await seededServer('prompt-order', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'A reply.' });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  await env.api.post('/api/connections', { url: model.url });
  chat = (await env.api.get<any>('/api/chats'))[0].id;
  const messages = (await env.api.get<any>(`/api/chats/${chat}`)).messages;
  await env.api.post(`/api/chats/${chat}/summary`, { base_rev: 0, content: SUMMARY, last_message_id: messages[0].id });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const order = (page: Page) => page.getByTestId('prompt-order');
const row = (page: Page, name: string) => order(page).getByRole('listitem').filter({ has: page.getByRole('checkbox', { name, exact: true }) });
const names = (page: Page) => order(page).getByRole('listitem').locator('.name').allInnerTexts();
const stored = async (scope = 'user') => (await env.api.get<any>(`/api/settings?scope=${scope}`)).entries;
const storedParts = async () => ((await stored()).prompt_parts_order?.value ?? []).map((r: any) => r.part) as string[];

async function openOrder(page: Page) {
  await page.goto(env.server.url);
  await openSettings(page, 'Prompt');
  await expect(row(page, 'Summary')).toBeVisible();
}

async function openChat(page: Page) {
  await page.goto(env.server.url);
  // On a phone the list can be behind the page that was open last.
  const chats = page.getByRole('button', { name: /^Chats/ }).filter({ visible: true });
  const first = page.locator('.list .row').filter({ visible: true }).first();
  await expect(chats.or(first).first()).toBeVisible();
  if (!(await first.isVisible())) await chats.first().click();
  await first.click();
}

/** The prompt the model gets for a new reply. */
async function sent(): Promise<string> {
  const gen = await env.api.post<any>(`/api/chats/${chat}/generate`, { kind: 'new' });
  await expect.poll(async () => (await env.api.get<any>(`/api/generations/${gen.id}`)).status).toBe('done');
  return model.requests.at(-1).prompt;
}

test('a part is moved with the buttons and by its handle', { tag: '@phone' }, async ({ page }) => {
  await openOrder(page);
  const first = await sent();
  expect(first.indexOf(CARD)).toBeGreaterThanOrEqual(0);
  expect(first.indexOf(SUMMARY)).toBeGreaterThan(first.indexOf(CARD));
  await expect(order(page).getByTestId('prompt-order-from')).toHaveText('This is the built-in order.');

  // Quick presses follow each other, and none of them is lost.
  const up = row(page, 'Summary').getByRole('button', { name: 'Move Summary up' });
  await up.focus();
  await page.keyboard.press('Enter');
  await expect.poll(async () => (await storedParts()).indexOf('summary')).toBe(9);
  await expect(up).toBeFocused();
  for (let i = 0; i < 3; i++) await up.click({ noWaitAfter: true });
  await expect.poll(async () => (await storedParts()).indexOf('summary')).toBe(6);
  await expect(order(page).getByTestId('prompt-order-from')).toHaveText('This order is set here.');
  await expect(page.getByText('Changed elsewhere')).toHaveCount(0);

  await row(page, 'System prompt').scrollIntoViewIfNeeded();
  const handle = (await row(page, 'Summary').getByRole('button', { name: 'Drag to move Summary' }).boundingBox())!;
  const top = (await row(page, 'System prompt').boundingBox())!;
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(top.x + 40, top.y + top.height / 2, { steps: 5 });
  await page.mouse.move(top.x + 40, top.y + 3, { steps: 3 });
  await page.mouse.up();
  await expect.poll(async () => (await names(page)).slice(0, 3)).toEqual(['World Info before the card', 'Summary', 'System prompt']);
  await expect.poll(async () => (await storedParts())[1]).toBe('summary');

  const now = await sent();
  expect(now.indexOf(SUMMARY)).toBeGreaterThanOrEqual(0);
  expect(now.indexOf(SUMMARY)).toBeLessThan(now.indexOf(CARD));
});

test('a part that is switched off is not sent', { tag: '@phone' }, async ({ page }) => {
  await openOrder(page);
  await row(page, 'Description').getByRole('checkbox').uncheck();
  await expect.poll(async () => (await stored()).prompt_parts_order.value.filter((r: any) => !r.on)).toEqual([{ part: 'description', on: false }]);
  const prompt = await sent();
  expect(prompt).not.toContain(CARD);
  expect(prompt).toContain(SUMMARY);
  // It keeps its place, also after a reload.
  const before = await names(page);
  await page.reload();
  await expect(row(page, 'Description').getByRole('checkbox')).not.toBeChecked();
  expect(await names(page)).toEqual(before);
});

test('the page is saved as a preset, and a chat uses that one', { tag: '@phone' }, async ({ page }) => {
  await openOrder(page);
  await order(page).getByRole('button', { name: 'Save as preset…' }).click();
  const ask = page.getByRole('dialog').filter({ hasText: 'Name of the new preset' });
  await ask.getByRole('textbox').fill('Summary first');
  await ask.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Saved the preset "Summary first".')).toBeVisible();

  await order(page).getByRole('button', { name: 'Reset the order' }).click();
  await expect(order(page).getByTestId('prompt-order-from')).toHaveText('This is the built-in order.');
  await expect.poll(async () => 'prompt_parts_order' in (await stored())).toBe(false);
  expect(await sent()).toContain(CARD);

  // The preset kept both the order and the switch.
  await changeFor(page, 'Summary first');
  await expect(row(page, 'Description').getByRole('checkbox')).not.toBeChecked();
  expect((await names(page))[1]).toBe('Summary');

  await openChat(page);
  await page.getByTestId('chat-connection').click();
  const dialog = page.getByRole('dialog', { name: 'Connection and preset' });
  await choose(dialog.getByRole('combobox', { name: 'Preset for This chat' }), 'Summary first');
  await expect(dialog.getByTestId('chat-connection-now')).toContainText('Preset: Summary first (set on this chat).');
  const prompt = await sent();
  expect(prompt).not.toContain(CARD);
  expect(prompt).toContain(SUMMARY);
});

test('switching the summary off asks about automatic summaries', { tag: '@phone' }, async ({ page }) => {
  await env.api.setUserSetting('summary_auto_every', 50);
  await openOrder(page);
  const box = row(page, 'Summary').getByRole('checkbox');
  const ask = page.getByRole('alertdialog');
  await box.click();
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(box).toBeChecked();
  expect('prompt_parts_order' in (await stored())).toBe(false);

  await box.click();
  await ask.getByRole('button', { name: 'Keep writing them, without sending them' }).click();
  await expect(box).not.toBeChecked();
  await expect.poll(async () => (await stored()).summary_auto_when_off?.value).toBe(true);
  const answer = row(page, 'Summary').getByRole('combobox', { name: 'Automatic summaries' });
  await expect(answer).toContainText('Written, not sent');
  await choose(answer, 'Paused');
  await expect.poll(async () => (await stored()).summary_auto_when_off?.value).toBe(false);

  await openSettings(page, 'Long chats');
  await openFold(page, 'More summary settings');
  await page.getByRole('switch', { name: 'Keep writing summaries while Summary is switched off' }).check();
  await expect.poll(async () => (await stored()).summary_auto_when_off?.value).toBe(true);
});

test('the summary panel says that it is switched off', { tag: '@phone' }, async ({ page }) => {
  // The chat leaves the preset, so it follows the order for all chats.
  const { rev } = (await stored(`chat:${chat}`)).preset;
  await env.api.post('/api/settings', { changes: [{ scope: `chat:${chat}`, key: 'preset', value: null, base_rev: rev }] });
  await openChat(page);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  const note = page.getByTestId('summary-switched-off');
  await expect(note).toContainText('Summary is switched off in the prompt order, so this is not sent to the model. Automatic updates go on.');
  // Switched on elsewhere, it goes away here.
  await env.api.setUserSetting('prompt_parts_order', null);
  await expect(note).toHaveCount(0);
});

test('an open chat with a summary does not keep asking for it', { tag: '@phone' }, async ({ page }) => {
  let asked = 0;
  page.on('request', (r) => (asked += r.url().endsWith(`/api/chats/${chat}/summary`) ? 1 : 0));
  await openChat(page);
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
  await expect.poll(() => asked).toBeGreaterThan(0);
  await page.waitForTimeout(1000);
  expect(asked).toBeLessThan(5);
});

test('a preset with prompt entries has its own order', { tag: '@phone' }, async ({ page }) => {
  const file = { prompts: [{ identifier: 'main', content: 'MAIN' }], prompt_order: [{ character_id: 100001, order: [{ identifier: 'main', enabled: true }] }] };
  await openOrder(page);
  await openSettings(page, 'Presets');
  await page.getByTestId('preset-file').setInputFiles({ name: 'Haiku.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(file)) });
  await expect(page.getByRole('heading', { name: /^Haiku/ })).toBeVisible();
  const id = (await env.api.get<any>('/api/presets')).find((p: any) => p.name === 'Haiku').id;
  await env.api.setUserSetting('preset', id);
  await page.goto(env.server.url);
  await openSettings(page, 'Prompt');
  await expect(order(page)).toContainText('The preset "Haiku" sets the order with its own prompt entries.');
  await expect(order(page).getByRole('checkbox')).toHaveCount(0);
  await expect(page.locator('[data-setting="system_prompt"]')).toContainText('Haiku sends its own prompt entries instead.');
  await order(page).getByRole('button', { name: 'Open its entries' }).click();
  await expect(page.getByRole('heading', { name: /^Haiku/ })).toBeVisible();
  await expect(page.getByTestId('prompt-entry').first()).toContainText('main');
});

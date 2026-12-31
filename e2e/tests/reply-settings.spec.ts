// SPDX-License-Identifier: AGPL-3.0-or-later

// Reply settings, Presets and Prompt (UI-20, #891): a value is set for all
// chats, a connection and a preset, the model gets the right one, and the
// page says which one that is. Presets are added, copied, renamed, used and
// deleted in one list.

import { expect, type Page, type Route, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { changeFor, openFold, openPreset, openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let chat: number;
let connection: { id: number; name: string };
let slow: number;

test.beforeAll(async () => {
  env = await seededServer('reply-settings', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'A reply.' });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  connection = await env.api.post('/api/connections', { url: model.url });
  chat = (await env.api.get<any>('/api/chats'))[0].id;
  slow = (await env.api.post<any>('/api/presets', { name: 'Slow burn' })).id;
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const row = (page: Page, key: string) => page.locator(`[data-setting="${key}"]`).filter({ visible: true });
const box = (page: Page, key: string) => page.getByTestId(`reply-${key}`);
const entries = async (scope = 'user') => (await env.api.get<any>(`/api/settings?scope=${scope}`)).entries;

async function open(page: Page, name: string) {
  await page.goto(env.server.url);
  await openSettings(page, name);
}

async function set(page: Page, key: string, value: string) {
  await box(page, key).fill(value);
  await box(page, key).press('Tab');
}

/**
 * Holds back the answer to the next save until `release`. The route stays on
 * for the whole test: taking it off, as `times: 1` does, can hide the page's
 * next request from Playwright.
 */
async function holdNextSave(page: Page) {
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  let first = true;
  await page.route('**/api/settings', async (route) => {
    if (!first || route.request().method() !== 'POST') return route.fallback();
    first = false;
    const response = await route.fetch();
    await held;
    await route.fulfill({ response });
  });
  const answered = page.waitForResponse((r) => r.url().endsWith('/api/settings') && r.request().method() === 'POST');
  return { release, answered };
}

/** What the model gets for a new reply. */
async function sent(): Promise<any> {
  const gen = await env.api.post<any>(`/api/chats/${chat}/generate`, { kind: 'new' });
  await expect.poll(async () => (await env.api.get<any>(`/api/generations/${gen.id}`)).status).toBe('done');
  return model.requests.at(-1);
}

test('a value for all chats, a connection and a preset: the closest is sent, and the page says so', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'Reply settings');
  await expect(row(page, 'replies.place')).toContainText('Used in every chat.');
  await set(page, 'sampler.temperature', '0.9');
  await expect(row(page, 'sampler.temperature')).toContainText('Changed by you');
  await expect.poll(async () => (await entries())['sampler.temperature']?.value).toBe(0.9);
  expect((await sent()).temperature).toBe(0.9);

  await changeFor(page, connection.name);
  await expect(box(page, 'sampler.temperature')).toHaveValue('');
  await expect(box(page, 'sampler.temperature')).toHaveAttribute('placeholder', '0.9');
  await expect(box(page, 'max_tokens')).toHaveAttribute('placeholder', '300');
  await set(page, 'sampler.temperature', '0.7');
  await expect(row(page, 'sampler.temperature')).toContainText('Set here');
  await expect.poll(async () => (await entries(`connection:${connection.id}`))['sampler.temperature']?.value).toBe(0.7);
  expect((await sent()).temperature).toBe(0.7);

  await changeFor(page, 'Slow burn');
  await expect(box(page, 'sampler.temperature')).toHaveAttribute('placeholder', '0.7');
  await set(page, 'sampler.temperature', '0.8');
  await openFold(page, 'More samplers');
  await set(page, 'sampler.top_k', '40');
  await expect(page.locator('summary').filter({ hasText: 'More samplers' })).toContainText('17 settings · 1 changed');
  await expect.poll(async () => Object.keys(await entries(`preset:${slow}`)).sort()).toEqual(['sampler.temperature', 'sampler.top_k']);
  // Not in use yet, so replies go on as before.
  expect((await sent()).temperature).toBe(0.7);

  // The page hears that the preset is in use now.
  await changeFor(page, 'All chats');
  await expect(row(page, 'sampler.temperature')).toContainText(`${connection.name} uses 0.7 instead.`);
  await env.api.setUserSetting('preset', slow);
  await expect(row(page, 'sampler.temperature')).toContainText('Slow burn uses 0.8 instead.');
  await expect(row(page, 'replies.place')).toContainText('The preset in use, Slow burn, wins where it sets a value.');
  await expect(box(page, 'sampler.temperature')).toHaveValue('0.9');
  const now = await sent();
  expect([now.temperature, now.top_k]).toEqual([0.8, 40]);

  // Reset takes each away, and the next wider one is used.
  await changeFor(page, 'Slow burn (in use)');
  await page.getByRole('button', { name: 'Reset Temperature' }).click();
  await expect(box(page, 'sampler.temperature')).toHaveValue('');
  await expect(box(page, 'sampler.temperature')).toBeFocused();
  await expect.poll(async () => 'sampler.temperature' in (await entries(`preset:${slow}`))).toBe(false);
  expect((await sent()).temperature).toBe(0.7);
  await changeFor(page, connection.name);
  await page.getByRole('button', { name: 'Reset Temperature' }).click();
  await expect.poll(async () => 'sampler.temperature' in (await entries(`connection:${connection.id}`))).toBe(false);
  expect((await sent()).temperature).toBe(0.9);
});

test('the DRY range is sent, 0 as the whole context, and Reset leaves it to the model server', { tag: '@phone' }, async ({ page }) => {
  expect(await sent()).not.toHaveProperty('dry_penalty_last_n');
  await open(page, 'Reply settings');
  await openFold(page, 'More samplers');
  await set(page, 'sampler.dry_range', '2048');
  await expect(row(page, 'sampler.dry_range')).toContainText('Changed by you');
  await expect.poll(async () => (await entries())['sampler.dry_range']?.value).toBe(2048);
  expect((await sent()).dry_penalty_last_n).toBe(2048);

  await set(page, 'sampler.dry_range', '0');
  await expect.poll(async () => (await entries())['sampler.dry_range']?.value).toBe(0);
  const whole = await sent();
  expect(whole.max_context_length).toBeGreaterThan(0);
  expect(whole.dry_penalty_last_n).toBe(whole.max_context_length);

  await page.getByRole('button', { name: 'Reset DRY range' }).click();
  await expect.poll(async () => 'sampler.dry_range' in (await entries())).toBe(false);
  expect(await sent()).not.toHaveProperty('dry_penalty_last_n');
});

test('two quick Resets of values from an older samplers object both count', { tag: '@phone' }, async ({ page }) => {
  await env.api.setUserSetting('samplers', { temperature: 0.9, min_p: 0.1, top_k: 40 });
  await open(page, 'Reply settings');
  await expect(box(page, 'sampler.min_p')).toHaveValue('0.1');
  await page.route('**/api/settings', async (route) => {
    if (route.request().method() === 'POST') await new Promise((r) => setTimeout(r, 400));
    await route.fallback();
  });
  await page.getByRole('button', { name: 'Reset Temperature' }).click();
  await page.getByRole('button', { name: 'Reset Min P' }).click();
  await expect.poll(async () => (await entries()).samplers?.value).toEqual({ top_k: 40 });
  await expect(box(page, 'sampler.temperature')).toHaveValue('');
  await expect(box(page, 'sampler.min_p')).toHaveValue('');
  await expect(page.locator('.toast').filter({ hasText: /changed somewhere else/ })).toHaveCount(0);
  await env.api.setUserSetting('samplers', null);
});

test('an on or off setting can stay the same for a connection', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'Reply settings');
  await page.getByRole('switch', { name: 'Finish cut-off sentences' }).check();
  await expect.poll(async () => (await entries()).finish_sentences?.value).toBe(true);
  await changeFor(page, connection.name);
  const pick = page.getByRole('combobox', { name: 'Finish cut-off sentences' });
  await expect(pick).toContainText('Same (On)');
  const stored = async () => (await entries(`connection:${connection.id}`)).finish_sentences?.value;
  await choose(pick, 'Off');
  await expect.poll(stored).toBe(false);
  await expect(row(page, 'finish_sentences')).toContainText('Set here');
  await choose(pick, 'Same (On)');
  await expect.poll(stored).toBeUndefined();
  await changeFor(page, 'All chats');
  await page.getByRole('switch', { name: 'Finish cut-off sentences' }).uncheck();
  await expect.poll(async () => 'finish_sentences' in (await entries())).toBe(false);
});

test('a change made in another tab is shown and not overwritten', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'Reply settings');
  await expect(box(page, 'sampler.min_p')).toBeVisible();
  // The other tab saves while this one is on its way. The route stays on, as in `holdNextSave`.
  let first = true;
  await page.route('**/api/settings', async (route) => {
    if (!first || route.request().method() !== 'POST') return route.fallback();
    first = false;
    await env.api.setUserSetting('sampler.min_p', 0.05);
    await route.continue();
  });
  await set(page, 'sampler.min_p', '0.2');
  await expect(page.locator('.toast').filter({ hasText: /changed somewhere else/ })).toBeVisible();
  await expect(box(page, 'sampler.min_p')).toHaveValue('0.05');
  expect((await entries())['sampler.min_p'].value).toBe(0.05);
  // From there on it can be changed.
  await set(page, 'sampler.min_p', '0.2');
  await expect.poll(async () => (await entries())['sampler.min_p'].value).toBe(0.2);
  await env.api.setUserSetting('sampler.min_p', null);
  await expect(box(page, 'sampler.min_p')).toHaveValue('');
});

test('a setting cleared in another tab stays cleared when the answer to a save comes late', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'Reply settings');
  await expect(box(page, 'sampler.min_p')).toBeVisible();
  const { release, answered } = await holdNextSave(page);
  await set(page, 'sampler.min_p', '0.2');
  // The page hears of its own save, then of the clearing, and only then gets the answer.
  await expect(row(page, 'sampler.min_p')).toContainText('Changed by you');
  await env.api.setUserSetting('sampler.min_p', null);
  await expect(row(page, 'sampler.min_p')).not.toContainText('Changed by you');
  // What follows a save of all chats' settings: the page reads them again.
  const reread = page.waitForResponse((r) => r.url().endsWith('/api/settings?scope=user'));
  release();
  await answered;
  await reread;
  await expect(box(page, 'sampler.min_p')).toHaveValue('');
  await expect(row(page, 'sampler.min_p')).not.toContainText('Changed by you');
  // It is an unset one again, so the next save is no conflict.
  await set(page, 'sampler.min_p', '0.3');
  await expect.poll(async () => (await entries())['sampler.min_p']?.value).toBe(0.3);
  await env.api.setUserSetting('sampler.min_p', null);
  await expect(box(page, 'sampler.min_p')).toHaveValue('');
});

test('an app-wide setting cleared in another tab stays cleared when the answer to a save comes late', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'Characters');
  const latest = row(page, 'library.follow_latest').getByRole('checkbox');
  await expect(latest).not.toBeChecked();
  const { release, answered } = await holdNextSave(page);
  await latest.check();
  await expect.poll(async () => (await entries())['library.follow_latest']?.value).toBe(true);
  await env.api.setUserSetting('library.follow_latest', null);
  // The page heard of its own save and of the clearing. Only then it gets the answer.
  await expect(latest).not.toBeChecked();
  release();
  await (await answered).finished();
  await expect(latest).not.toBeChecked();
  // One click turns it on again, without a conflict.
  await latest.click();
  await expect.poll(async () => (await entries())['library.follow_latest']?.value).toBe(true);
  await expect(latest).toBeChecked();
  await env.api.setUserSetting('library.follow_latest', null);
  await expect(latest).not.toBeChecked();
});

test('presets are used, added, copied, renamed, edited and deleted in one list', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'Presets');
  const item = (name: string) => page.getByRole('list', { name: 'Your presets' }).getByRole('listitem').filter({ has: page.getByRole('button', { name, exact: true }) });
  await expect(item('Slow burn')).toContainText('In use');
  await page.getByRole('button', { name: 'Copy Slow burn' }).click();
  await expect(page.getByRole('heading', { name: 'Slow burn copy' })).toBeFocused();
  await page.getByRole('button', { name: 'All presets' }).click();
  await expect(page.getByRole('button', { name: 'Slow burn copy', exact: true })).toBeFocused();
  await expect(item('Slow burn copy')).not.toContainText('In use');

  await page.getByRole('button', { name: 'Rename Slow burn copy' }).click();
  await page.getByRole('dialog').getByRole('textbox').fill('Banter');
  await page.getByRole('dialog').getByRole('textbox').press('Enter');
  await openPreset(page, 'Banter');
  // The section box and the buttons after it do not cover each other.
  const section = (await page.getByRole('combobox', { name: 'Section' }).boundingBox())!;
  const values = (await page.getByRole('button', { name: 'Edit its values' }).boundingBox())!;
  expect(section.x + section.width <= values.x || section.y + section.height <= values.y).toBe(true);
  await page.getByRole('button', { name: 'Edit its values' }).click();
  await expect(page.getByRole('combobox', { name: 'Change these for' }).filter({ visible: true })).toContainText('Banter');
  await openFold(page, 'More samplers');
  await expect(box(page, 'sampler.top_k')).toHaveValue('40');
  await set(page, 'max_tokens', '150');

  await openSettings(page, 'Presets');
  await openPreset(page, 'Banter');
  await page.getByRole('button', { name: 'Edit its system prompt and order' }).click();
  await page.getByRole('textbox', { name: 'System prompt' }).fill('Keep it short, MARKER.');
  await page.getByRole('textbox', { name: 'System prompt' }).press('Tab');
  await openSettings(page, 'Presets');
  const active = page.getByRole('combobox', { name: 'Active preset' });
  await active.click();
  await page.getByRole('option', { name: 'Banter', exact: true }).click();
  await expect(item('Banter')).toContainText('In use');
  const request = await sent();
  expect(request.max_length).toBe(150);
  expect(request.prompt).toContain('Keep it short, MARKER.');

  await page.getByRole('button', { name: 'Delete Banter' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Confirm' }).click();
  await expect(item('Banter')).toHaveCount(0);
  await expect.poll(async () => 'preset' in (await entries())).toBe(false);
  // The pages that had it picked go back to all chats.
  await openSettings(page, 'Prompt');
  await expect(page.getByRole('combobox', { name: 'Change these for' }).filter({ visible: true })).toContainText('All chats');

  await openSettings(page, 'Presets');
  await page.getByRole('textbox', { name: 'New preset name' }).fill('Fresh');
  await page.getByRole('button', { name: 'Add preset' }).click();
  await expect(page.getByRole('heading', { name: /^Fresh ./ })).toBeVisible();
});

test('the system prompt is edited on Prompt, and says when a preset has its own', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'Prompt');
  const prompt = page.getByRole('textbox', { name: 'System prompt' });
  await prompt.fill('ALLCHATS prompt.');
  await prompt.press('Tab');
  await expect.poll(async () => (await entries()).system_prompt?.value).toBe('ALLCHATS prompt.');
  expect((await sent()).prompt).toContain('ALLCHATS prompt.');
  await changeFor(page, 'Slow burn');
  await expect(prompt).toHaveValue('');
  await expect(prompt).toHaveAttribute('placeholder', 'ALLCHATS prompt.');
  await prompt.fill('SLOWLY.');
  await prompt.press('Tab');
  await expect.poll(async () => (await entries(`preset:${slow}`)).system_prompt?.value).toBe('SLOWLY.');
  await env.api.setUserSetting('preset', slow);
  await changeFor(page, 'All chats');
  await expect(row(page, 'system_prompt')).toContainText('Slow burn has its own system prompt and uses that instead.');
  await page.getByRole('button', { name: 'Reset System prompt' }).click();
  await expect.poll(async () => 'system_prompt' in (await entries())).toBe(false);
});

test('text that could not be saved stays in the box', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'Prompt');
  const prompt = page.getByRole('textbox', { name: 'System prompt' });
  await expect(prompt).toHaveValue('');
  for (const [fail, says, typed] of [
    [(r: Route) => r.abort(), /your change was not saved/, 'Long and dear to me.'],
    [(r: Route) => r.fulfill({ status: 500, body: '' }), /your change may not be saved/, 'Long and dear to me!'],
  ] as const) {
    const handler = (r: Route) => (r.request().method() === 'POST' ? fail(r) : r.fallback());
    await page.route('**/api/settings', handler);
    // A box left with the same text as before saves nothing, so each try types its own.
    await prompt.fill(typed);
    const failed = page.locator('.toast');
    await prompt.press('Tab');
    // These saves are not queued, so nothing may promise to send them again.
    await expect(failed.filter({ hasText: says })).toBeVisible();
    await expect(failed.filter({ hasText: /sent again/ })).toHaveCount(0);
    await page.waitForTimeout(200);
    await expect(prompt).toHaveValue(typed);
    await page.unroute('**/api/settings', handler);
  }
  await prompt.fill('Long and dear to me, still.');
  await prompt.press('Tab');
  await expect.poll(async () => (await entries()).system_prompt?.value).toBe('Long and dear to me, still.');
  await env.api.setUserSetting('system_prompt', null);
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// What Settings opens on (UI-21, #892): the connection, preset and persona for
// all chats, changed in place, and on a computer the settings that differ from
// their default, each with a Reset that can be undone.

import { expect, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { indexRow, openSettings, settingsIndex, settingsPage } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let chat: number;

test.beforeAll(async () => {
  env = await seededServer('settings-overview', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'A reply.' });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  chat = (await env.api.get<any>('/api/chats'))[0].id;
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const phone = () => test.info().project.name === 'phone';
const inUse = (page: Page) => page.getByRole('region', { name: 'In use now' }).filter({ visible: true });
const pick = (page: Page, name: string) => inUse(page).getByRole('combobox', { name, exact: true });
const changed = (page: Page) => page.getByRole('region', { name: /^Changed by you/ });
const line = (page: Page, id: string) => page.locator(`[data-changed="${id}"]`);
const entries = async () => (await env.api.get<any>('/api/settings?scope=user')).entries;
const toast = (page: Page, text: string) => page.locator('.toast').filter({ hasText: text });

async function open(page: Page) {
  await page.goto(env.server.url);
  await openSettings(page);
  await expect(inUse(page)).toBeVisible();
}

/** What the model gets for a new reply. */
async function sent(): Promise<any> {
  const gen = await env.api.post<any>(`/api/chats/${chat}/generate`, { kind: 'new' });
  await expect.poll(async () => (await env.api.get<any>(`/api/generations/${gen.id}`)).status).toBe('done');
  return model.requests.at(-1);
}

test('without a connection it offers to add one', { tag: '@phone' }, async ({ page }) => {
  // The phone run starts on its own server state, so this holds for both.
  await open(page);
  await inUse(page).getByRole('button', { name: 'Add a connection' }).click();
  await expect(settingsPage(page, 'Connections')).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Server address' })).toBeInViewport();
});

test('the connection, preset and persona are changed in place, and the next request uses them', { tag: '@phone' }, async ({ page }) => {
  const first = await env.api.post<any>('/api/connections', { url: model.url, name: 'First' });
  const second = await env.api.post<any>('/api/connections', { url: model.url, name: 'Second' });
  const calm = await env.api.post<any>('/api/presets', { name: 'Calm' });
  await env.api.post('/api/settings', { changes: [{ scope: `preset:${calm.id}`, key: 'sampler.temperature', value: 0.35, base_rev: 0 }] });
  for (const p of await env.api.get<any[]>('/api/personas')) await env.api.post('/api/trash/delete', { kind: 'persona', id: p.id, base_rev: p.rev });

  await open(page);
  // In front of the index on a phone, beside it on a computer.
  await expect(settingsIndex(page)).toBeVisible();
  await expect(changed(page)).toHaveCount(phone() ? 0 : 1);
  if (phone()) {
    const top = (await inUse(page).boundingBox())!;
    expect(top.y + top.height).toBeLessThanOrEqual((await indexRow(page, 'Connections').boundingBox())!.y);
  }
  await expect(pick(page, 'Connection')).toContainText('First');
  await expect(inUse(page).getByRole('button', { name: 'Add a persona' })).toBeVisible();

  await choose(pick(page, 'Connection'), 'Second');
  await expect.poll(async () => (await entries()).connection?.value).toBe(second.id);
  await choose(pick(page, 'Preset'), 'Calm');
  await expect.poll(async () => (await entries()).preset?.value).toBe(calm.id);
  expect((await sent()).temperature).toBe(0.35);

  // Made and changed elsewhere, shown here.
  await env.api.post('/api/personas', { name: 'Ash', description: 'Ash is a sailor.' });
  await env.api.post('/api/personas', { name: 'Bo', description: 'Bo is a baker.' });
  await expect(pick(page, 'Persona')).toContainText('Ash');
  await choose(pick(page, 'Persona'), 'Bo');
  await expect(pick(page, 'Persona')).toContainText('Bo');
  await expect.poll(async () => (await env.api.get<any[]>('/api/personas')).find((p) => p.is_default).name).toBe('Bo');
  expect((await sent()).prompt).toContain('Bo is a baker.');

  await env.api.setUserSetting('connection', first.id);
  await expect(pick(page, 'Connection')).toContainText('First');
  await choose(pick(page, 'Preset'), 'None');
  await expect.poll(async () => 'preset' in (await entries())).toBe(false);
  expect((await sent()).temperature).not.toBe(0.35);
});

test('a preset of the connection is named, and so is a connection that was deleted', { tag: '@phone' }, async ({ page }) => {
  const [first] = await env.api.get<any[]>('/api/connections');
  const calm = (await env.api.get<any[]>('/api/presets')).find((p) => p.name === 'Calm');
  await env.api.setUserSetting('connection', first.id);
  await open(page);
  await env.api.post('/api/settings', { changes: [{ scope: `connection:${first.id}`, key: 'preset', value: calm.id, base_rev: 0 }] });
  await expect(inUse(page)).toContainText(`${first.name} uses Calm instead.`);
  await env.api.setUserSetting('connection', 999_999);
  await expect(inUse(page)).toContainText('The connection you picked was deleted. Pick another one.');
  await choose(pick(page, 'Connection'), first.name);
  await expect(inUse(page)).not.toContainText('was deleted');
});

test('lists that could not be loaded can be asked for again', { tag: '@phone' }, async ({ page }) => {
  await page.route('**/api/personas', (r) => r.abort());
  await open(page);
  await expect(inUse(page)).toContainText('could not be loaded');
  await expect(inUse(page).getByRole('button', { name: 'Add a connection' })).toHaveCount(0);
  await page.unroute('**/api/personas');
  await inUse(page).getByRole('button', { name: 'Try again' }).click();
  await expect(pick(page, 'Persona')).toBeVisible();
});

test('a changed setting is listed, reset and brought back', async ({ page }) => {
  await open(page);
  await expect(changed(page)).toContainText('Changed by you (0)');
  await indexRow(page, 'Reply settings').click();
  await page.getByTestId('reply-max_tokens').fill('400');
  await page.getByTestId('reply-max_tokens').press('Tab');
  await expect.poll(async () => (await entries()).max_tokens?.value).toBe(400);

  await settingsIndex(page).getByRole('button', { name: 'Overview' }).click();
  await expect(settingsIndex(page).locator('[aria-current="page"]')).toHaveText('Overview');
  await expect(changed(page)).toContainText('Changed by you (1)');
  await expect(line(page, 'max_tokens')).toContainText('Reply length: 400 tokens');
  await expect(line(page, 'max_tokens')).toContainText('Reply settings');

  // Another device changes some, and a permission, which is no setting here.
  await env.api.setUserSetting('system_prompt', `Write well. ${'And at length. '.repeat(40)}`);
  await env.api.setUserSetting('tool_rounds', 8);
  await env.api.setUserSetting('tool.roll_dice', 'ask');
  await expect(changed(page)).toContainText('Changed by you (3)');
  await expect(line(page, 'system_prompt')).toContainText(/System prompt: Write well\. .*…/);
  expect((await line(page, 'system_prompt').innerText()).length).toBeLessThan(130);

  await line(page, 'max_tokens').getByRole('button', { name: 'Reset Reply length' }).click();
  await expect(line(page, 'max_tokens')).toHaveCount(0);
  await expect(line(page, 'system_prompt').getByRole('button', { name: 'Reset System prompt' })).toBeFocused();
  expect('max_tokens' in (await entries())).toBe(false);
  await toast(page, 'Reply length is back to its default.').getByRole('button', { name: 'Undo' }).click();
  await expect(line(page, 'max_tokens')).toContainText('400');
  expect((await entries()).max_tokens.value).toBe(400);

  // The name leads to the setting.
  await line(page, 'tool_rounds').getByRole('button', { name: /^Most rounds|rounds/i }).first().click();
  await expect(settingsPage(page, 'Tools and skills')).toBeVisible();
  await expect(page.locator('[data-marked]')).toHaveAttribute('data-setting', 'tool_rounds');
});

test('the DRY range is listed with its unit and can be reset', async ({ page }) => {
  await env.api.setUserSetting('sampler.dry_range', 2048);
  await open(page);
  await expect(line(page, 'sampler.dry_range')).toContainText('DRY range: 2048 tokens');
  await line(page, 'sampler.dry_range').getByRole('button', { name: 'Reset DRY range' }).click();
  await expect(line(page, 'sampler.dry_range')).toHaveCount(0);
  expect('sampler.dry_range' in (await entries())).toBe(false);
});

test('the grammar fix limit is listed and can be reset', async ({ page }) => {
  await env.api.setUserSetting('grammar_limit', 60);
  await open(page);
  await expect(line(page, 'grammar_limit')).toContainText('Grammar fix limit: 60 % of the words');
  await line(page, 'grammar_limit').getByRole('button', { name: 'Reset Grammar fix limit' }).click();
  await expect(line(page, 'grammar_limit')).toHaveCount(0);
  expect('grammar_limit' in (await entries())).toBe(false);
});

test('a reset does not take away a change made meanwhile', async ({ page }) => {
  await env.api.setUserSetting('tool_rounds', 8);
  await open(page);
  await expect(line(page, 'tool_rounds')).toContainText('8');
  await page.route('**/api/settings', async (route) => {
    if (route.request().method() !== 'POST') return route.fallback();
    await env.api.setUserSetting('tool_rounds', 12);
    await route.continue();
  }, { times: 1 });
  await line(page, 'tool_rounds').locator('.reset').click();
  await expect(toast(page, 'changed somewhere else')).toBeVisible();
  await expect(line(page, 'tool_rounds')).toContainText('12');
  expect((await entries()).tool_rounds.value).toBe(12);
});

test('card files are switched off by Reset and on again by Undo', async ({ page }) => {
  await env.api.post('/api/card-folder/start', { folder: '' });
  await open(page);
  await line(page, 'card_folder').locator('.reset').click();
  await expect.poll(async () => 'library.folder' in (await entries())).toBe(false);
  await toast(page, 'back to its default').getByRole('button', { name: 'Undo' }).click();
  await expect.poll(async () => (await entries())['library.folder']?.value).toBe(true);
  await expect(line(page, 'card_folder')).toBeVisible();
});

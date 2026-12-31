// SPDX-License-Identifier: AGPL-3.0-or-later

// The prompt entries (#692) and numbers (#876) of a SillyTavern chat
// completion preset: it is imported, picked for a chat, shown in the prompt
// inspector and sent with a reply. It can be the active preset too.

import { type Page, expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { changeFor, openPreset, openSettings as openSettingsPage } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

const haiku = {
  chat_completion_source: 'openai',
  temperature: 0.42,
  top_k: 0,
  openai_max_context: 3000,
  openai_max_tokens: 123,
  prompts: [
    { identifier: 'main', name: 'Main', role: 'system', content: 'MARKER write in haiku.' },
    { identifier: 'chatHistory', name: 'Chat History', marker: true },
    { identifier: 'style', name: 'Style note', role: 'system', content: 'STYLE for {{char}}.' },
    { identifier: 'spare', name: 'Spare', role: 'system', content: 'SPARE' },
  ],
  prompt_order: [
    {
      character_id: 100001,
      order: [
        { identifier: 'main', enabled: true },
        { identifier: 'chatHistory', enabled: true },
        { identifier: 'style', enabled: true },
        { identifier: 'spare', enabled: false },
      ],
    },
  ],
};

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('preset-prompts', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'Rain on the old road.' });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  await env.api.post('/api/connections', { url: model.url });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function openSettings(page: Page, name: string) {
  await page.goto(env.server.url);
  await openSettingsPage(page, name);
}

test('a chat completion preset file is imported', { tag: '@phone' }, async ({ page }) => {
  await openSettings(page, 'Presets');
  await page.getByTestId('preset-file').setInputFiles({ name: 'Haiku.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(haiku)) });
  await expect(page.getByRole('heading', { name: /^Haiku/ })).toBeVisible();
});

test('a chat uses it: its entries show in the inspector and reach the model', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
  await page.getByTestId('chat-connection').click();
  const dialog = page.getByRole('dialog', { name: 'Connection and preset' });
  await choose(dialog.getByRole('combobox', { name: 'Preset for This chat' }), 'Haiku');
  await expect(dialog.getByTestId('chat-connection-now')).toContainText('Preset: Haiku (set on this chat).');
  await dialog.getByRole('button', { name: 'Close' }).click();

  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: /See and edit the prompt/ }).click();
  const inspector = page.getByRole('dialog');
  for (const [source, text] of [
    ['preset: Main', 'MARKER write in haiku.'],
    ['preset: Style note', 'STYLE for Seed 000.'],
  ] as const) {
    const part = inspector.locator('details').filter({ has: page.getByText(source, { exact: true }) });
    await part.locator('summary').click();
    await expect(part.locator('pre').last()).toContainText(text);
  }
  await inspector.getByRole('button', { name: 'Close', exact: true }).first().click();

  await page.getByRole('textbox', { name: 'Message' }).fill('Is the road wet?');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await expect(page.locator('article.msg').last()).toContainText('Rain on the old road.');
  const request = model.requests.at(-1);
  expect([request.temperature, request.max_context_length, request.max_length]).toEqual([0.42, 3000, 123]);
  const sent = request.prompt as string;
  expect(sent).toMatch(/MARKER write in haiku\.[^]*Is the road wet\?[^]*STYLE for Seed 000\./);
  expect(sent).not.toContain('SPARE');
});

test('it can be the active preset for every chat', { tag: '@phone' }, async ({ page }) => {
  await openSettings(page, 'Presets');
  const box = page.getByRole('combobox', { name: 'Active preset' });
  await box.click();
  await box.fill('Haiku');
  await page.getByRole('option', { name: 'Haiku', exact: true }).first().click();
  const id = (await env.api.get('/api/presets')).find((p: any) => p.name === 'Haiku').id;
  await expect.poll(async () => (await env.api.get('/api/settings?scope=user')).entries.preset?.value).toBe(id);
  // Its numbers apply without copying, and show where nothing else is set.
  await openPreset(page, 'Haiku');
  await page.getByRole('button', { name: 'Edit its values' }).click();
  const value = (key: string) => page.getByTestId(`reply-${key}`);
  await expect(value('max_tokens')).toHaveAttribute('placeholder', '123');
  await expect(value('context_length')).toHaveAttribute('placeholder', '3000');
  await expect(value('sampler.temperature')).toHaveAttribute('placeholder', '0.42');
  await expect(value('sampler.top_k')).toHaveAttribute('placeholder', '0');
  await expect(value('sampler.top_p')).toHaveAttribute('placeholder', 'Server default');
  // For all chats, the page says that the preset wins.
  await changeFor(page, 'All chats');
  await expect(page.locator('[data-setting="sampler.temperature"]')).toContainText('Haiku uses 0.42 instead.');
  await expect(page.locator('[data-setting="sampler.top_p"]')).not.toContainText('instead');

  // Emptying a number on the Presets page takes it out, and it can come back.
  await openSettings(page, 'Presets');
  await openPreset(page, 'Haiku');
  const field = page.locator('label').filter({ has: page.getByText('temperature', { exact: true }) }).locator('input');
  const file = async () => (await env.api.get(`/api/presets/${id}`)).data;
  await field.fill('');
  await field.press('Tab');
  await expect.poll(async () => 'temperature' in (await file())).toBe(false);
  await expect(field).toHaveValue('');
  await field.fill('0.42');
  await field.press('Tab');
  await expect.poll(async () => (await file()).temperature).toBe(0.42);
});

test('a preset that leaves no room still shows in the inspector', { tag: '@phone' }, async ({ page }) => {
  const [main, ...others] = haiku.prompts;
  const huge = { ...haiku, prompts: [{ ...main, content: 'HUGE entry. '.repeat(2500) }, ...others] };
  await openSettings(page, 'Presets');
  await page.getByTestId('preset-file').setInputFiles({ name: 'Huge.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(huge)) });
  await expect(page.getByRole('heading', { name: /^Huge/ })).toBeVisible();

  await page.goto(env.server.url);
  // A phone opens the settings tab again instead of the list.
  if (test.info().project.name === 'phone') await page.getByRole('button', { name: 'Chats', exact: true }).click();
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  await page.getByTestId('chat-connection').click();
  const dialog = page.getByRole('dialog', { name: 'Connection and preset' });
  await choose(dialog.getByRole('combobox', { name: 'Preset for This chat' }), 'Huge');
  await expect(dialog.getByTestId('chat-connection-now')).toContainText('Preset: Huge (set on this chat).');
  await dialog.getByRole('button', { name: 'Close' }).click();

  const before = model.requests.length;
  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: /See and edit the prompt/ }).click();
  const inspector = page.getByRole('dialog');
  await expect(inspector.getByRole('alert')).toContainText('do not fit in the context');
  const part = inspector.locator('details').filter({ has: page.getByText('preset: Main', { exact: true }) });
  await part.locator('summary').click();
  await expect(part.locator('pre').last()).toContainText('HUGE entry.');
  await expect(inspector.getByRole('button', { name: 'Send', exact: true })).toBeDisabled();
  expect(model.requests.length).toBe(before);

  // An edited prompt is sent as written, so it can be made to fit here.
  await inspector.getByRole('tab', { name: 'Edit' }).click();
  await inspector.getByRole('textbox', { name: 'Prompt text' }).fill('SHORT prompt.');
  await expect(inspector.getByRole('alert')).toContainText('the newest message may be missing');
  await inspector.getByRole('button', { name: 'Send edited prompt' }).click();
  await expect.poll(() => model.requests.at(-1).prompt).toBe('SHORT prompt.');
});

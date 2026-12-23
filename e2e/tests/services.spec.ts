// SPDX-License-Identifier: AGPL-3.0-or-later

// Adding a service by name (GEN-10) and getting replies from it, against
// stand-ins for a hosted service and the AI Horde.

import { expect, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let mistral: FakeModel;
let horde: FakeModel;
let novelai: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('services', { cards: 2, chats: 2, quickReplies: false });
  mistral = await startFakeModel({ kind: 'openai', reply: 'A named service answers.', delayMs: 5 });
  horde = await startFakeModel({ kind: 'horde', reply: 'A volunteer answers.', polls: 1 });
  novelai = await startFakeModel({ kind: 'novelai', reply: 'A storyteller answers.', delayMs: 5 });
  for (const url of [mistral.url, horde.url, novelai.url]) await env.api.post('/api/endpoints/approve', { url });
});

test.afterAll(async () => {
  await env?.server.stop();
  await mistral?.close();
  await horde?.close();
  await novelai?.close();
  cleanScratch();
});

async function openConnections(page: Page) {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).first().click();
  await page.getByRole('button', { name: 'Connections…' }).click();
  await expect(page.getByRole('heading', { name: 'Connections', level: 1 })).toBeVisible();
}

async function send(page: Page, chat: string, text: string) {
  await page.goto(env.server.url);
  await page.locator('.list button.row').filter({ hasText: chat }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill(text);
  await box.press('Enter');
}

test('picking a service fills in its address, and its rules hold for replies', async ({ page }) => {
  await openConnections(page);
  const service = page.getByRole('combobox', { name: 'Service' });
  const address = page.getByRole('textbox', { name: 'Server address' });
  await choose(service, 'Groq');
  await expect(address).toHaveValue('https://api.groq.com/openai/v1');
  await choose(service, 'vLLM');
  await expect(address).toHaveValue('');
  await expect(address).toHaveAttribute('placeholder', 'http://127.0.0.1:8000/v1');
  await choose(service, 'Mistral');
  await expect(address).toHaveValue('https://api.mistral.ai/v1');

  await address.fill(`${mistral.url}/v1`);
  await page.getByRole('button', { name: 'Check', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Server found' });
  await expect(dialog).toContainText('Mistral');
  // Mistral only takes chats, so there is no choice of API style.
  await expect(dialog.getByRole('checkbox')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Add connection' }).click();
  await expect(page.locator('li').filter({ hasText: 'fake-chat' })).toContainText('Mistral');

  await env.api.setUserSetting('sampler.min_p', 0.05);
  await env.api.setUserSetting('sampler.seed', 7);
  await send(page, 'Seed 000', 'Who is there?');
  await expect(page.getByText('A named service answers.', { exact: true })).toBeVisible();
  const sent = mistral.requests.at(-1);
  expect(sent.min_p).toBeUndefined();
  expect(sent.seed).toBeUndefined();
  expect(sent.random_seed).toBe(7);
});

test('the AI Horde: a wrong key is explained, a reply arrives, and Stop cancels it there', async ({ page }) => {
  await openConnections(page);
  await choose(page.getByRole('combobox', { name: 'Service' }), 'AI Horde');
  const address = page.getByRole('textbox', { name: 'Server address' });
  await expect(address).toHaveValue('https://aihorde.net/api');
  await address.fill(`${horde.url}/api`);
  const key = page.getByLabel('API key', { exact: true });
  await key.fill('wrong');
  await page.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(page.getByRole('alert')).toContainText('leave the key empty');
  await key.fill('');
  await page.getByRole('button', { name: 'Check', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Server found' });
  await expect(dialog).toContainText('AI Horde');
  await expect(dialog).toContainText('replies appear when they are complete');
  await dialog.getByRole('button', { name: 'Add connection' }).click();
  const row = page.locator('li').filter({ hasText: 'AI Horde' });
  await row.getByRole('button', { name: 'Use for replies' }).click();
  await expect(row).toContainText('used for replies');

  await send(page, 'Seed 001', 'Anyone out there?');
  await expect(page.getByText('A volunteer answers.', { exact: true })).toBeVisible({ timeout: 15_000 });
  expect(horde.requests).toHaveLength(1);
  expect(horde.aborted).toHaveLength(0);

  // While it waits there, the chat says how many are ahead, also after a reload.
  horde.setPolls(30);
  await send(page, 'Seed 001', 'And again?');
  const place = page.getByText(/^\d+ requests are ahead of this one at the service\.$/);
  await expect(place).toBeVisible({ timeout: 15_000 });
  await page.reload();
  await expect(place).toBeVisible();
  await expect.poll(() => horde.requests.length).toBe(2);
  await page.getByRole('button', { name: /^Stop/ }).first().click();
  await expect.poll(() => horde.aborted).toEqual(['job-2']);
});

test('NovelAI: adding it says automatic summaries stay off, and none is sent after a reply', async ({ page }) => {
  await openConnections(page);
  await choose(page.getByRole('combobox', { name: 'Service' }), 'NovelAI');
  await page.getByRole('textbox', { name: 'Server address' }).fill(novelai.url);
  await page.getByLabel('API key', { exact: true }).fill('any');
  await page.getByRole('button', { name: 'Check', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Server found' });
  await expect(dialog).toContainText('Automatic summaries stay off for NovelAI');
  await dialog.getByRole('button', { name: 'Add connection' }).click();
  const row = page.locator('li').filter({ hasText: 'glm-4-6' });
  await expect(row).toBeVisible();
  // A first connection is used for replies by itself; a later one is not.
  const added = (await env.api.get<any[]>('/api/connections')).find((c) => c.kind === 'novelai');
  await env.api.setUserSetting('connection', added.id);

  await env.api.setUserSetting('summary_auto_every', 1);
  await send(page, 'Seed 000', 'Tell me a story.');
  await expect(page.getByText('A storyteller answers.', { exact: true })).toBeVisible();

  // Summarize still works when a person presses it.
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  const panel = page.getByRole('dialog', { name: 'Chat summary' });
  await expect(panel.getByRole('textbox', { name: 'Draft summary' })).toHaveCount(0);
  expect(novelai.requests).toHaveLength(1);
  novelai.setReply('A story was told.');
  await panel.getByRole('button', { name: 'Summarize', exact: true }).click();
  await expect(panel.getByRole('textbox', { name: 'Draft summary' })).toHaveValue('A story was told.');
  expect(novelai.requests).toHaveLength(2);
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// A model's thinking shows in its own block while it is written, folds away
// when the reply starts and is still there after a reload (CHAT-08).

import { expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('thinking', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({
    kind: 'openai',
    thinking: 'The guard looks tired, so she will be kind.',
    reply: 'Sit down, friend, and rest a while.',
    delayMs: 250,
  });
  const url = `${model.url}/v1`;
  await env.api.post('/api/endpoints/approve', { url });
  await env.api.post('/api/connections', { url, kind: 'openai_chat' });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

test('thinking opens while it is written, folds for the reply and survives a reload', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await page.locator('.list button.row').filter({ hasText: 'Seed 000' }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('May I come in?');
  await page.getByRole('button', { name: 'Send', exact: true }).click();

  const block = page.locator('details.reasoning');
  await expect(block).toHaveAttribute('open', '');
  await expect(block.locator('summary')).toContainText('Thinking…');
  await expect(block).toContainText('The guard looks');

  // The reply starts: the block folds by itself.
  await expect(block).not.toHaveAttribute('open');
  await expect(page.getByText('Sit down, friend, and rest a while.', { exact: true })).toBeVisible();
  await expect(block.locator('summary')).toContainText('Thought (9 words)');

  await page.reload();
  await expect(block).not.toHaveAttribute('open');
  await block.locator('summary').click();
  await expect(block).toContainText('The guard looks tired, so she will be kind.');
});

test('thinking a local model writes in its reply shows in the block too', async ({ page }) => {
  const local = await startFakeModel({ reply: '<think>She looks tired.</think>Take the chair by the fire.' });
  try {
    await env.api.post('/api/endpoints/approve', { url: local.url });
    const added = await env.api.post('/api/connections', { url: local.url });
    await env.api.setUserSetting('connection', added.id ?? added.connection?.id);

    await page.goto(env.server.url);
    await page.locator('.list button.row').filter({ hasText: 'Seed 000' }).click();
    await page.getByRole('textbox', { name: 'Message' }).fill('Where may I sit?');
    await page.getByRole('button', { name: 'Send', exact: true }).click();

    await expect(page.getByText('Take the chair by the fire.', { exact: true })).toBeVisible();
    const block = page.locator('details.reasoning').last();
    await block.locator('summary').click();
    await expect(block).toContainText('She looks tired.');
  } finally {
    await local.close();
  }
});

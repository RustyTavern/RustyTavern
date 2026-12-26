// SPDX-License-Identifier: AGPL-3.0-or-later

// "Try in this tab" (#493): reply length is set for this tab only, goes out
// with the next reply, and is kept for the chat only when the user says so.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let openai: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('tab-tweaks', { cards: 1, chats: 1, quickReplies: false });
  openai = await startFakeModel({ kind: 'openai', reply: 'Noted.', delayMs: 5 });
  const conn = await env.api.addConnection(`${openai.url}/v1`, { kind: 'openai_chat' });
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
});

test.afterAll(async () => {
  await env?.server.stop();
  await openai?.close();
  cleanScratch();
});

test('reply length set in Try in this tab goes out with the next reply', async ({ page }) => {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();

  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /Try in this tab/ }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Reply length (max tokens)').fill('77');
  await dialog.getByLabel('Reply length (max tokens)').blur();
  await dialog.getByRole('button', { name: 'Close' }).click();

  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('Hello there');
  await box.press('Enter');
  await expect(page.getByText('Noted.', { exact: true })).toHaveCount(1);
  await expect.poll(() => openai.requests.length).toBe(1);
  expect(openai.requests[0].max_tokens ?? openai.requests[0].max_completion_tokens).toBe(77);

  // Clear puts the saved value back for the next reply.
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /Try in this tab/ }).click();
  await dialog.getByRole('button', { name: 'Clear', exact: true }).click();
  await expect(dialog.getByLabel('Reply length (max tokens)')).toHaveValue('');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await box.fill('And again');
  await box.press('Enter');
  await expect.poll(() => openai.requests.length).toBe(2);
  expect(openai.requests[1].max_tokens ?? openai.requests[1].max_completion_tokens).not.toBe(77);
});

test('empty boxes show the number a reply would use, and none where the backend decides', async ({ page }) => {
  await env.api.setUserSetting('sampler.temperature', 0.35);
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: /Try in this tab/ }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByLabel('Temperature')).toHaveAttribute('placeholder', '0.35');
  // No setting gives a number here, so none is made up.
  await expect(dialog.getByLabel('Top P')).toHaveAttribute('placeholder', 'backend default');
  await expect(dialog.getByLabel('Reply length (max tokens)')).toHaveAttribute('placeholder', '300');
});

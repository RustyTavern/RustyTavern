// SPDX-License-Identifier: AGPL-3.0-or-later

// The cursor stays in the message box: after Send is clicked, and when a tab
// is shown again. Desktop only; on a phone a focused box raises the keyboard.

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('composer-focus', { cards: 2, chats: 2, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Noted.', delayMs: 50 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const focusedIsBox = (page: Page) => page.evaluate(() => document.activeElement?.getAttribute('aria-label') === 'Message');

test('the box keeps focus after clicking Send', async ({ page }) => {
  await page.goto(env.server.url);
  await page.locator('.list .row').first().click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('Hello there.');
  await page.locator('button.send').click();
  await expect(page.getByText('Hello there.', { exact: true })).toBeVisible();
  expect(await focusedIsBox(page)).toBe(true);
});

test('switching back to a chat tab puts the cursor in its box', async ({ page }) => {
  await page.goto(env.server.url);
  await page.locator('.list .row').nth(0).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
  await page.locator('.list .row').nth(1).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
  await expect.poll(() => focusedIsBox(page)).toBe(true);
});

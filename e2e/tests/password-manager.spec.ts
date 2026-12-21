// SPDX-License-Identifier: AGPL-3.0-or-later

// Password managers must not offer to save anything from the chat screen (#455).

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('pwmgr', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('every field on the chat screen tells password managers to ignore it', async ({ page }) => {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .item').first().click();
  await page.getByRole('button', { name: 'More' }).first().click().catch(() => undefined);
  const bad = await page.evaluate(() =>
    [...document.querySelectorAll('input:not([type=file]), textarea, form')]
      .filter((e) => !e.closest('[data-credential]') && !e.hasAttribute('data-1p-ignore'))
      .map((e) => e.outerHTML.slice(0, 80)),
  );
  expect(bad).toEqual([]);
});

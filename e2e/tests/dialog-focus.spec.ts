// SPDX-License-Identifier: AGPL-3.0-or-later

// Dialogs take focus, keep Tab inside and give focus back to the opener (#749).

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('dialog-focus', { cards: 2, chats: 2, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const insideDialog = (page: Page) => page.evaluate(() => !!document.activeElement?.closest('[role="dialog"]'));

async function checkDialog(page: Page, opener: ReturnType<Page['getByRole']>, name: RegExp | string, returnsTo = opener) {
  await opener.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('dialog', { name })).toBeVisible();
  expect(await insideDialog(page)).toBe(true);
  for (let i = 0; i < 40; i++) {
    await page.keyboard.press('Tab');
    expect(await insideDialog(page)).toBe(true);
  }
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name })).toHaveCount(0);
  await expect(returnsTo).toBeFocused();
}

test('new group chat dialog holds focus and returns it on Esc', async ({ page }) => {
  await page.goto(env.server.url);
  const plus = page.getByRole('button', { name: 'New chat or group' });
  await plus.click();
  await page.getByRole('menuitem', { name: 'New group chat' }).click();
  await expect(page.getByRole('dialog', { name: 'New group chat' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(plus).toBeFocused();
  await plus.click();
  await checkDialog(page, page.getByRole('menuitem', { name: 'New group chat' }), 'New group chat', plus);
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// Pick lists are drawn by the page, not by the browser: the Servo window
// cannot open a native <select> on macOS or Linux (#234). The list opens,
// follows the keyboard and picks, and no page uses a native select.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { choose } from '../lib/select.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('select', { cards: 3, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('a pick list opens, picks by click and by keyboard, and no native select is used', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters' }).first().click();
  const sort = page.getByRole('combobox', { name: 'Sort by' });
  await expect(sort).toHaveText('Name');
  await expect(page.locator('select')).toHaveCount(0);

  await sort.click();
  const list = page.getByRole('listbox', { name: 'Sort by' });
  await expect(list.getByRole('option')).toHaveCount(4);
  await list.getByRole('option', { name: 'Newest', exact: true }).click();
  await expect(list).toHaveCount(0);
  await expect(sort).toHaveText('Newest');

  // Keyboard: open, move, pick.
  await sort.focus();
  await page.keyboard.press('ArrowDown');
  await expect(list).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(list).toHaveCount(0);
  await expect(sort).not.toHaveText('Newest');

  // Escape closes the list and keeps the focus on the control.
  await sort.click();
  await page.keyboard.press('Escape');
  await expect(list).toHaveCount(0);
  await expect(sort).toBeFocused();

  // A click elsewhere closes it without picking.
  await choose(page.getByRole('combobox', { name: 'Random from' }), 'any');
  await sort.click();
  await expect(list).toBeVisible();
  await page.mouse.click(2, 2);
  await expect(list).toHaveCount(0);
});

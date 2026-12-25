// SPDX-License-Identifier: AGPL-3.0-or-later

// Clicking the dim area outside a dialog (#449): Smart, Always and Never.
// Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('dialog-click-outside', { cards: 2, chats: 2, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function open(page: Page, mode: 'smart' | 'always' | 'never') {
  await env.api.setUserSetting('ui.dialog_click_outside', mode);
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
}

// The dim area is the dialog's overlay; a click at its corner is outside the box.
const outside = (page: Page) => page.mouse.click(2, 2);

async function confirmDialog(page: Page) {
  await page.getByRole('button', { name: /^Move .* to trash$/ }).first().click();
  const dlg = page.getByRole('alertdialog');
  await expect(dlg).toBeVisible();
  return dlg;
}

async function typedDialog(page: Page) {
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: 'New', exact: true }).click();
  const dlg = page.getByRole('dialog', { name: 'Name of the new character' });
  await expect(dlg).toBeVisible();
  return dlg;
}

test('Smart: an outside click closes a confirm, never a dialog with a text field', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'smart');
  const confirm = await confirmDialog(page);
  await outside(page);
  await expect(confirm).toHaveCount(0);

  const typed = await typedDialog(page);
  await typed.getByRole('textbox').fill('half typed');
  await outside(page);
  await expect(typed).toBeVisible();
  await expect(typed.getByRole('textbox')).toHaveValue('half typed');
  await page.keyboard.press('Escape');
  await expect(typed).toHaveCount(0);
});

test('Always: an outside click closes every dialog', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'always');
  const confirm = await confirmDialog(page);
  await outside(page);
  await expect(confirm).toHaveCount(0);

  const typed = await typedDialog(page);
  await outside(page);
  await expect(typed).toHaveCount(0);
});

test('Never: an outside click closes nothing, Esc and Cancel still do', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'never');
  const confirm = await confirmDialog(page);
  await outside(page);
  await expect(confirm).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(confirm).toHaveCount(0);

  const again = await confirmDialog(page);
  await outside(page);
  await again.getByRole('button', { name: 'Cancel' }).click();
  await expect(again).toHaveCount(0);
});

test('a press that starts inside the dialog and ends outside never closes it', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'always');
  const dlg = await confirmDialog(page);
  const box = (await dlg.getByRole('button', { name: 'Cancel' }).boundingBox())!;
  await page.mouse.move(box.x + 4, box.y + 4);
  await page.mouse.down();
  await page.mouse.move(2, 2);
  await page.mouse.up();
  await expect(dlg).toBeVisible();
});

test('the setting is chosen in Settings and saved', { tag: '@phone' }, async ({ page }) => {
  await open(page, 'smart');
  await openSettings(page, 'Tabs and notifications');
  await page.getByRole('radio', { name: 'Never', exact: true }).check();
  await expect.poll(async () => (await env.api.get<any>('/api/settings?scope=user')).entries['ui.dialog_click_outside']?.value).toBe('never');
});

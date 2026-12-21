// SPDX-License-Identifier: AGPL-3.0-or-later

// Questions are asked in the app, not with the browser's prompt() and
// confirm() boxes (#408): New character and Rename chat.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('dialogs', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('New character asks for the name in a modal', async ({ page }) => {
  let native = 0;
  page.on('dialog', (d) => {
    native++;
    void d.dismiss();
  });
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: 'New', exact: true }).click();
  const dlg = page.getByRole('dialog', { name: 'Name of the new character' });
  await expect(dlg).toBeVisible();
  const ok = dlg.getByRole('button', { name: 'Confirm' });
  await expect(ok).toBeDisabled();

  // Esc cancels and creates nothing.
  await page.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);

  await page.getByRole('button', { name: 'New', exact: true }).click();
  await dlg.getByRole('textbox').fill('Modal Test');
  await page.keyboard.press('Enter');
  await expect(dlg).toHaveCount(0);
  await expect.poll(async () => (await env.api.get<any>('/api/characters')).characters.some((c: any) => c.name === 'Modal Test')).toBe(true);
  expect(native).toBe(0);
});

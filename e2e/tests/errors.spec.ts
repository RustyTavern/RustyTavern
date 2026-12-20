// SPDX-License-Identifier: AGPL-3.0-or-later

// Server errors reach people as the client's catalog sentence for the error
// code (docs/i18n.md, i18n slice 2), so they follow the locale.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

const PASSWORD = 'e2e-errors-password';
let env: Env;

test.beforeAll(async () => {
  env = await seededServer('errors', { cards: 1, chats: 0, quickReplies: false }, { password: PASSWORD });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function badLogin(page: import('@playwright/test').Page, search: string) {
  await page.goto(`${env.server.url}/${search}`);
  await page.locator('input[autocomplete="username"]').fill('default');
  await page.locator('input[type="password"]').fill('not the password');
  await page.locator('form button.primary').click();
  return page.locator('form p.error[role="alert"]');
}

test('a refused login shows the catalog sentence for bad_login', async ({ page }) => {
  await expect(await badLogin(page, '')).toHaveText('That name and password do not match an account.');
});

test('the same error follows the pseudo-locale, so it comes from the catalog', async ({ page }) => {
  // en-XA accents every letter and wraps the text in brackets; the server's
  // English message would show up plain.
  await expect(await badLogin(page, '?locale=en-XA')).toHaveText(/^\[Ţĥáţ ñáɱé áñð þáššŵóŕð ðó ñóţ ɱáţçĥ áñ áççóúñţ\.~+\]$/);
});

test('an unknown pairing link explains how to get a new code', async ({ page }) => {
  await page.goto(`${env.server.url}/#/pair/${'0123456789abcdef'.repeat(2)}`);
  await expect(page.getByText('This pairing code is not valid. On a device that is signed in, open Settings')).toBeVisible();
});

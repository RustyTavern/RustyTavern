// SPDX-License-Identifier: AGPL-3.0-or-later

// The admin and data pages (administration, trash, clean up, settings history,
// search) take their text from the string catalog (i18n slice 6b), so in the
// pseudo-locale every label shows accented. Plain English here would mean a
// string skipped the catalog.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('admin-i18n', { cards: 2, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const ACCENTS: Record<string, string> = Object.fromEntries(
  [...'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ'].map((c, i) => [c, [...'áƀçðéƒĝĥíĵķļɱñóþǫŕšţúṽŵẋýžÁƁÇÐÉƑĜĤÍĴĶĻṀÑÓÞǪŔŠŢÚṼŴẊÝŽ'][i]]),
);
/** The en-XA form of an English message, without its padding and brackets. */
const xa = (s: string) => s.replace(/[A-Za-z]/g, (c) => ACCENTS[c] ?? c);

test('administration, trash, clean up and search follow the pseudo-locale', async ({ page }) => {
  await page.goto(`${env.server.url}/?locale=en-XA`);

  await page.getByRole('button', { name: xa('Settings') }).first().click();
  await expect(page.getByRole('heading', { name: xa('Safe mode and settings history') })).toBeVisible();
  await expect(page.getByRole('button', { name: xa('Take a snapshot of my settings') })).toBeVisible();

  // The link to the admin page belongs to the settings slice and may still be English.
  await page.getByRole('button', { name: /Server administration|Šéŕṽéŕ áðɱíñíšţŕáţíóñ/ }).click();
  await expect(page.getByRole('heading', { name: xa('Server administration') })).toBeVisible();
  await expect(page.getByRole('heading', { name: xa('Accounts') })).toBeVisible();
  await expect(page.getByText(xa('Replies being written'))).toBeVisible();
  await expect(page.locator('dt', { hasText: xa('Database') })).toBeVisible();
  await expect(page.getByRole('button', { name: xa('Back up the database now') })).toBeVisible();

  // Anchored: a chat row's "Move … to trash" button also contains the word.
  await page.getByRole('button', { name: new RegExp(`^\\[${xa('Trash')}`) }).first().click();
  await expect(page.getByRole('heading', { name: xa('Trash') })).toBeVisible();
  // Settings stays open beside the other pages (split view), and has the same button.
  const trash = page.locator('.pane:not(.hidden)', { has: page.getByRole('heading', { name: xa('Trash') }) });
  await trash.getByRole('button', { name: xa('Clean up chats and characters…') }).click();
  await expect(page.getByRole('heading', { name: xa('Clean up') })).toBeVisible();
  await expect(page.getByRole('button', { name: xa('Look again') })).toBeVisible();

  await page.getByTitle(xa('Search messages in all chats')).first().click();
  await expect(page.getByRole('searchbox', { name: xa('Search messages') })).toBeVisible();
  await expect(page.getByText(xa('All chats'))).toBeVisible();
});

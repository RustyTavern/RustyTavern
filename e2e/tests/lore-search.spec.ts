// SPDX-License-Identifier: AGPL-3.0-or-later

// Finding a lorebook by name on the World Info page (#924).

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('lore-search', { cards: 1, chats: 1, quickReplies: false });
  for (const name of ['World Atlas', 'Hero Notes', 'Tavern Rumors']) await env.api.post('/api/lorebooks', { name });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('the lorebook list filters by name, says when nothing matches and clears', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'World Info');
  const box = page.getByRole('searchbox', { name: 'Search lorebooks' });
  const book = (name: string) => page.getByRole('button', { name, exact: true });
  await expect(book('World Atlas')).toBeVisible();

  await box.fill('NOTES');
  await expect(book('Hero Notes')).toBeVisible();
  await expect(book('World Atlas')).toHaveCount(0);
  await expect(book('Tavern Rumors')).toHaveCount(0);

  // An open book stays open when the list hides it.
  await book('Hero Notes').click();
  await box.fill('zzz');
  await expect(page.getByText('No lorebook matches “zzz”.')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Hero Notes' })).toBeVisible();

  await box.fill('');
  await expect(book('World Atlas')).toBeVisible();
  await expect(book('Tavern Rumors')).toBeVisible();
});

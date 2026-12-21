// SPDX-License-Identifier: AGPL-3.0-or-later

// Similar tags on the Tags page: spelling variants come first with their
// reason, and pairs that differ by a whole word stay out.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('tag-suggest', { cards: 6, chats: 0, quickReplies: false }, { env: { RUSTYTAVERN_TEST_EMBEDDER: 'hash' } });
  // One card per tag: tags that share cards are taken to be different things.
  const cards = (await env.api.get<any>('/api/characters?limit=50')).characters;
  const names = ['elf', 'elves', 'thick_thighs', 'smooth_thighs', 'small_breasts', 'medium_breasts'];
  for (const [i, name] of names.entries()) {
    const tag = await env.api.post('/api/tags', { name });
    await env.api.post('/api/tags/assign', { tag_id: tag.id ?? tag.tag?.id, character_ids: [cards[i].id] });
  }
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('suggests plurals with their reason and not tags that differ by a word', async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: 'Manage tags' }).click();
  await page.getByRole('button', { name: 'Find similar tags' }).click();
  await expect(page.getByText('plural', { exact: true })).toBeVisible();
  await expect(page.locator('section.suggest').getByText('smooth_thighs')).toHaveCount(0);
  await expect(page.locator('section.suggest').getByText('medium_breasts')).toHaveCount(0);
  // Even when meaning matches are on, whole-word differences stay out.
  await page.getByRole('checkbox', { name: 'Also match by meaning' }).check();
  await page.getByRole('button', { name: 'Look again' }).click();
  await expect(page.getByText('plural', { exact: true })).toBeVisible();
  await expect(page.locator('section.suggest').getByText('smooth_thighs')).toHaveCount(0);
  await expect(page.locator('section.suggest').getByText('medium_breasts')).toHaveCount(0);
});

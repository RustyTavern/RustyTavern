// SPDX-License-Identifier: AGPL-3.0-or-later

// Runbook part E: search by meaning, turned on in Settings and used from the
// search page. The server runs with the stand-in embedder
// (RUSTYTAVERN_TEST_EMBEDDER=hash), so CI downloads no model and the
// ranking is by shared word stems, not real meaning: this checks the wiring
// (indexing, the two modes, scores, opening a result), not model quality.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, until } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let chatId: number;

test.beforeAll(async () => {
  env = await seededServer('search', { cards: 3, chats: 3, quickReplies: false }, { env: { RUSTYTAVERN_TEST_EMBEDDER: 'hash' } });
  const chats = await env.api.get<any[]>('/api/chats');
  chatId = chats.find((c) => c.members.includes('Seed 001')).id;
  await env.api.post(`/api/chats/${chatId}/messages`, { text: 'The dragons were sleeping under the old oak tree.' });
  await env.api.post(`/api/chats/${chatId}/messages`, { text: 'A storm rolls over the mill at night.' });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('turning it on in Settings prepares every message', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Search');
  await page.getByRole('checkbox', { name: 'Search by meaning' }).check();
  const s = await until('every message to be prepared', async () => {
    const j = await env.api.get<any>('/api/search/status');
    return j.meaning && j.total > 0 && j.indexed === j.total ? j : null;
  }, 30_000);
  // Every swipe counts, so there are more texts than messages.
  expect(s.total).toBeGreaterThan(env.seeded.messages + 2);
});

test('meaning finds a message that words do not, with a score, and opens its chat at it', async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByTitle('Search messages in all chats').click();
  const box = page.getByRole('searchbox', { name: 'Search messages' });

  await box.fill('dragons sleeping under oaks');
  await page.getByRole('group', { name: 'Search by' }).getByRole('button', { name: 'Words' }).click();
  await box.press('Enter');
  await expect(page.getByText(/^Nothing found/)).toBeVisible();

  await page.getByRole('group', { name: 'Search by' }).getByRole('button', { name: 'Meaning' }).click();
  const first = page.locator('.results .hit').first();
  await expect(first).toContainText('dragons were sleeping');
  await expect(first.getByTitle('How close in meaning')).toHaveText(/^\d+%$/);

  await first.click();
  // The search tab gives way to the chat, scrolled to the message.
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
  // The search tab stays open in the background (tabs are views).
  await expect(page.getByText('The dragons were sleeping under the old oak tree.', { exact: true }).filter({ visible: true })).toBeInViewport();
});

test('a single Japanese character inside a sentence is found and marked', async ({ page }) => {
  await env.api.post(`/api/chats/${chatId}/messages`, { text: '古い城の上で巨大な竜が眠っている。' });
  await page.goto(env.server.url);
  await page.getByTitle('Search messages in all chats').click();
  const box = page.getByRole('searchbox', { name: 'Search messages' });
  await page.getByRole('group', { name: 'Search by' }).getByRole('button', { name: 'Words' }).click();
  await box.fill('竜');
  await box.press('Enter');
  const hit = page.locator('.results .hit');
  await expect(hit).toHaveCount(1);
  await expect(hit.locator('mark')).toHaveText('竜');
});

test('a chat is read page by page', async () => {
  const last = await env.api.get<any>(`/api/chats/${chatId}/history?limit=1`);
  expect(last.messages[0].parts[0].content).toContain('竜');
  const before = await env.api.get<any>(`/api/chats/${chatId}/history?limit=2&from=${last.prev}`);
  expect(before.messages.at(-1).parts[0].content).toContain('A storm rolls');
  const after = await env.api.get<any>(`/api/chats/${chatId}/history?dir=after&from=${before.next}`);
  expect(after.messages.map((m: any) => m.id)).toEqual([last.messages[0].id]);
  expect(after.next).toBeNull();
});

test('meaning finds the end of a long message and shows that part', async ({ page }) => {
  const filler = 'They walked along the river and talked about nothing much at all. '.repeat(40);
  const ending = 'Grandmother baked blueberry pancakes for breakfast. Blueberry pancakes were her secret recipe, and everybody wanted seconds. '.repeat(4);
  await env.api.post(`/api/chats/${chatId}/messages`, { text: `${filler}\n\n${ending}` });
  await until('the long message to be prepared', async () => {
    const j = await env.api.get<any>('/api/search/status');
    return j.indexed === j.total ? j : null;
  }, 90_000);
  await page.goto(env.server.url);
  await page.getByTitle('Search messages in all chats').click();
  await page.getByRole('group', { name: 'Search by' }).getByRole('button', { name: 'Meaning' }).click();
  const box = page.getByRole('searchbox', { name: 'Search messages' });
  await box.fill('grandmothers baking blueberries, breakfasts of pancake recipes');
  await box.press('Enter');
  await expect(page.locator('.results .hit').first()).toContainText('blueberry pancakes', { ignoreCase: true });
});

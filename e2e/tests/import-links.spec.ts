// SPDX-License-Identifier: AGPL-3.0-or-later

// Importing several card links in one go: one per line, progress for each,
// and one bad link never stops the rest. The card sites are faked in the
// browser so no live site is called; the one link that is not a link at all
// is answered by the real server.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('import-links', { cards: 1, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('several links import one by one and failures stay for a retry', async ({ page }) => {
  const calls: string[] = [];
  await page.route('**/api/characters/import-url', async (route) => {
    const { url } = route.request().postDataJSON();
    if (!url.startsWith('http')) return route.fallback();
    calls.push(url);
    if (url.endsWith('/gone')) {
      return route.fulfill({ status: 404, contentType: 'application/json', body: JSON.stringify({ error: 'source_not_found', message: 'Could not get the card from Botbooru: not found.', outcome: 'rejected' }) });
    }
    if (url.endsWith('/have')) return route.fulfill({ json: { id: 1, existing: true } });
    return route.fulfill({ json: { id: 1, existing: false } });
  });

  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters' }).first().click();
  const box = page.getByRole('textbox', { name: 'Import from links' });
  await box.fill(
    ['https://example.com/a.png', 'https://example.com/gone', 'not a link', 'https://example.com/have', 'https://example.com/a.png', ''].join('\n'),
  );
  await page.getByRole('button', { name: 'Import 4 links' }).click();

  const results = page.getByRole('list', { name: 'Link import results' });
  await expect(results).toContainText('https://example.com/gone');
  await expect(results).toContainText('Could not get the card');
  await expect(results).toContainText('is not a link');
  await expect(results).toContainText('https://example.com/have');
  // Duplicate lines are sent once, and the bad link did not stop the ones after it.
  expect(calls).toEqual(['https://example.com/a.png', 'https://example.com/gone', 'https://example.com/have']);
  // Only the failed lines are left in the box.
  await expect(box).toHaveValue('https://example.com/gone\nnot a link');
});

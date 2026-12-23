// SPDX-License-Identifier: AGPL-3.0-or-later

// The swipe manager (CHAT-10): writing an earlier reply again keeps what
// follows, the overview lists every alternate, and removals can be undone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let kobold: FakeModel;

test.beforeEach(async () => {
  env = await seededServer('swipe-manager', { cards: 2, chats: 1, quickReplies: false });
  kobold = await startFakeModel({ kind: 'kobold', reply: 'The first gate opens.', delayMs: 10 });
  await env.api.addConnection(kobold.url);
});

test.afterEach(async () => {
  await env?.server.stop();
  await kobold?.close();
});

test.afterAll(() => cleanScratch());

/** Two turns on top of the seeded chat; resolves the first turn's reply. */
async function twoTurns(page: Page) {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).first().click();
  const box = page.getByRole('textbox', { name: 'Message' });
  const say = async (text: string, reply: string) => {
    kobold.setReply(reply);
    await box.fill(text);
    await page.locator('button.send').click();
    await expect(page.locator('article.msg').last()).toContainText(reply);
    await expect(page.locator('article.msg').last().locator('.swipes')).toBeVisible();
  };
  await say('Which gate?', 'The first gate opens.');
  await say('Go through it.', 'A long hall waits.');
  const row = page.locator('article.msg').filter({ hasText: 'Which gate?' });
  await expect(row).toHaveCount(1);
  return page.locator('article.msg').nth(-3);
}

test('an earlier reply gets a new alternate and later messages stay', { tag: '@phone' }, async ({ page }) => {
  const early = await twoTurns(page);
  const count = await page.locator('article.msg').count();
  kobold.setReply('The second gate opens.');
  await early.getByRole('button', { name: 'Message actions' }).click();
  await early.getByRole('button', { name: 'New alternate reply' }).click();
  await expect(early).toContainText('The second gate opens.');
  await expect(early.locator('.swipes .count')).toHaveText('2/2');
  await expect(page.locator('article.msg')).toHaveCount(count);
  await expect(page.locator('article.msg').last()).toContainText('A long hall waits.');
  const prompt = String(kobold.requests.at(-1).prompt);
  expect(prompt).toContain('Which gate?');
  expect(prompt).not.toContain('Go through it.');

  // The overview shows both; picking the other one keeps what follows.
  await early.locator('.swipes .count').click();
  const panel = early.getByRole('region', { name: 'Alternate replies' });
  await expect(panel.locator('ol li')).toHaveCount(2);
  await expect(panel.locator('ol li').nth(0)).toContainText('The first gate opens.');
  await expect(panel.locator('ol li').nth(1)).toContainText('The second gate opens.');
  await panel.locator('ol li').nth(0).getByRole('button', { name: 'Show' }).click();
  await expect(early.locator('.swipes .count')).toHaveText('1/2');
  await expect(page.locator('article.msg')).toHaveCount(count);
  await page.reload();
  await expect(page.locator('article.msg')).toHaveCount(count);
  await expect(early.locator('.swipes .count')).toHaveText('1/2');
});

test('keep only one alternate, undo it, and restore a removed one', async ({ page }) => {
  const early = await twoTurns(page);
  for (const [i, reply] of ['The second gate opens.', 'The third gate opens.'].entries()) {
    kobold.setReply(reply);
    await early.getByRole('button', { name: 'Message actions' }).click();
    await early.getByRole('button', { name: 'New alternate reply' }).click();
    await expect(early.locator('.swipes .count')).toHaveText(`${i + 2}/${i + 2}`);
  }
  await early.locator('.swipes .count').click();
  const panel = early.getByRole('region', { name: 'Alternate replies' });
  const items = panel.locator('ol li');
  await expect(items).toHaveCount(3);

  await items.nth(1).getByRole('button', { name: 'Keep only this' }).click();
  await expect(items).toHaveCount(1);
  await expect(items.first()).toContainText('The second gate opens.');
  await expect(panel.locator('ul li')).toHaveCount(2);
  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(items).toHaveCount(3);
  await expect(early.locator('.swipes .count')).toHaveText('3/3');
  await expect(panel.locator('ul li')).toHaveCount(0);

  // Remove one and bring it back from the list, in its old place.
  await items.nth(0).getByRole('button', { name: 'Remove' }).click();
  await expect(items).toHaveCount(2);
  await panel.locator('ul li').getByRole('button', { name: 'Restore' }).click();
  await expect(items).toHaveCount(3);
  await expect(items.nth(0)).toContainText('The first gate opens.');
  await expect(early.locator('.swipes .count')).toHaveText('3/3');
});

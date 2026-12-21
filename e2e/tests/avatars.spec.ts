// SPDX-License-Identifier: AGPL-3.0-or-later

// Character pictures in the chat list and on messages, the enlarged view,
// and the name that opens the card (#407). Desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('avatars', { cards: 2, chats: 2, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function showChats(page: Page): Promise<void> {
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
}

test('each chat in the list shows a loaded picture', async ({ page }) => {
  await page.goto(env.server.url);
  await showChats(page);
  const imgs = page.locator('.list .item img');
  await expect(imgs).toHaveCount(2);
  for (const img of await imgs.all()) {
    await expect(img).toBeVisible();
    expect(await img.evaluate((el: HTMLImageElement) => el.complete && el.naturalWidth > 0)).toBe(true);
  }
});

test('a picture opens large and a tap outside closes it', async ({ page }) => {
  await page.goto(env.server.url);
  await showChats(page);
  await page.locator('.list .item .avatar').first().click();
  const big = page.locator('.backdrop img');
  await expect(big).toBeVisible();
  await big.click();
  await expect(big).toBeVisible();
  await page.mouse.click(2, 2);
  await expect(big).toHaveCount(0);
});

test('message pictures load and the name opens the character card', async ({ page }) => {
  await page.goto(env.server.url);
  await showChats(page);
  await page.locator('.list .row').first().click();
  const pane = page.locator('.pane:not(.hidden)');
  const img = pane.locator('article.msg:not(.user) .avatar img').first();
  await expect(img).toBeVisible();
  expect(await img.evaluate((el: HTMLImageElement) => el.complete && el.naturalWidth > 0)).toBe(true);
  const name = pane.locator('article.msg:not(.user) button.name').first();
  const who = (await name.textContent())!.trim();
  await name.click();
  await expect(page.locator('.pane:not(.hidden) strong.title', { hasText: who })).toBeVisible();
});

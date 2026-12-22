// SPDX-License-Identifier: AGPL-3.0-or-later

// Files dropped on the Servo desktop window (#433). The window's host replays
// the drop with crates/rt-servo-host/src/drop.js; this runs that script in
// the real page the way the host does.

import { readFileSync } from 'node:fs';
import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { cardPng } from '../lib/seed.ts';

const REPLAY = readFileSync(new URL('../../crates/rt-servo-host/src/drop.js', import.meta.url), 'utf8');

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('servo-drop', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const png = (seed: number) => ({
  name: `${seed}.png`,
  type: 'image/png',
  data: cardPng({ name: `Pic ${seed}`, imageSeed: seed, size: 32 }).toString('base64'),
});

function hostDrop(page: Page, files: { name: string; type: string; data: string }[], point: [number, number] | null) {
  return page.evaluate(`(${REPLAY})(${JSON.stringify(files)}, ${JSON.stringify(point)})`);
}

async function openChat(page: Page) {
  await page.goto(env.server.url);
  await page.locator('.list .row').first().click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

test('files dropped on the chat are attached together', async ({ page }) => {
  await openChat(page);
  const box = (await page.locator('.chat').boundingBox())!;
  expect(await hostDrop(page, [png(1), png(2)], [box.x + box.width / 2, box.y + box.height / 2])).toBe(true);
  await expect(page.locator('.attached img')).toHaveCount(2);
  await expect(page.getByText('Drop images to attach them')).toHaveCount(0);
});

test('without a position the open chat gets the files, also when its tab has focus', async ({ page }) => {
  await openChat(page);
  await page.getByRole('textbox', { name: 'Message' }).focus();
  expect(await hostDrop(page, [png(3)], null)).toBe(true);
  await expect(page.locator('.attached img')).toHaveCount(1);

  await page.locator('[role=tab]').last().focus();
  expect(await hostDrop(page, [png(4)], null)).toBe(true);
  await expect(page.locator('.attached img')).toHaveCount(2);
});

test('a file the chat does not take is refused as by the attach button', async ({ page }) => {
  await openChat(page);
  await hostDrop(page, [{ name: 'notes.txt', type: 'text/plain', data: 'aGk=' }], null);
  await expect(page.locator('.attached').getByRole('alert')).toContainText('notes.txt is not a PNG, JPEG, GIF or WebP image.');
});

test('a drop where nothing takes files does nothing', async ({ page }) => {
  await openChat(page);
  await page.evaluate(() => {
    const cover = document.createElement('div');
    cover.style.cssText = 'position:fixed;inset:0;z-index:9999';
    document.body.append(cover);
  });
  expect(await hostDrop(page, [png(5)], [20, 20])).toBe(false);
  await expect(page.locator('.attached')).toHaveCount(0);
});

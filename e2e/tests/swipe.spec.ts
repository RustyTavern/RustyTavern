// SPDX-License-Identifier: AGPL-3.0-or-later

// A finger swipe on the last reply steps through its alternates (#439).
// The touches are sent through the devtools protocol, which is what a
// phone's screen produces.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('swipe', { cards: 2, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function finger(page: Page, from: [number, number], to: [number, number]): Promise<void> {
  const cdp = await page.context().newCDPSession(page);
  const at = ([x, y]: [number, number]) => [{ x, y, id: 1 }];
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: at(from) });
  for (let i = 1; i <= 5; i++) {
    const p: [number, number] = [from[0] + ((to[0] - from[0]) * i) / 5, from[1] + ((to[1] - from[1]) * i) / 5];
    await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: at(p) });
  }
  await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await cdp.detach();
}

test('swiping the last reply right goes back and left goes forward', { tag: '@phone' }, async ({ page }, info) => {
  test.skip(info.project.name !== 'phone', 'touch screens only');
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();

  const last = page.locator('article.msg').last();
  await expect(last.locator('.swipes .muted')).toHaveText('2/2');
  await last.scrollIntoViewIfNeeded();
  const b = (await last.boundingBox())!;
  const y = b.y + b.height / 2;
  const mid = b.x + b.width / 2;

  // Mostly vertical: a scroll, not a swipe.
  await finger(page, [mid, y - 20], [mid + 40, y + 20]);
  await expect(last.locator('.swipes .muted')).toHaveText('2/2');

  await finger(page, [mid - 80, y], [mid + 80, y]);
  await expect(last.locator('.swipes .muted')).toHaveText('1/2');
  await finger(page, [mid + 80, y], [mid - 80, y]);
  await expect(last.locator('.swipes .muted')).toHaveText('2/2');
});

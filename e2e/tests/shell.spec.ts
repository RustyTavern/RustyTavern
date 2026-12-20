// SPDX-License-Identifier: AGPL-3.0-or-later

// The app shell: the message box and the reconnect banner (#357, #358).
// Runs at desktop width and on a phone (playwright.config.ts).

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('shell', { cards: 3, chats: 3, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const draft = 'A draft long enough to wrap onto a second line on a phone, so the box has to grow to show it.';

async function openChat(page: Page, n: number): Promise<void> {
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').nth(n).click();
}

const box = (page: Page) => page.locator('.pane:not(.hidden) textarea[aria-label="Message"]');

// #357: a draft restored into a hidden tab measured 0 px and collapsed the box.
test('the message box fits a draft restored into a hidden tab', async ({ page }) => {
  await page.goto(env.server.url);
  await openChat(page, 0);
  await box(page).fill(draft);
  await expect(box(page)).toHaveValue(draft);
  const typed = (await box(page).boundingBox())!.height;
  // Drafts reach IndexedDB a moment after the last keystroke.
  await page.waitForTimeout(800);

  await openChat(page, 1);
  await page.reload();
  await expect(page.locator('.list .row').first()).toBeAttached();
  await openChat(page, 0);
  await expect(box(page)).toHaveValue(draft);

  const shown = (await box(page).boundingBox())!.height;
  // offsetHeight counts the border, as the size the box sets itself to does.
  const fits = await box(page).evaluate((el: HTMLTextAreaElement) => el.scrollHeight <= el.offsetHeight);
  expect(shown).toBeCloseTo(typed, 0);
  expect(fits).toBe(true);
});

// #358: the stream was restarted two seconds after it opened, which showed
// the banner while the server was up.
test('no reconnect banner on load while the server is up', async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as { bannerSeen: boolean };
    w.bannerSeen = false;
    new MutationObserver(() => {
      if (document.querySelector('.conn')) w.bannerSeen = true;
    }).observe(document, { subtree: true, childList: true });
  });
  await page.goto(env.server.url);
  await expect(page.locator('.list .row').first()).toBeVisible();
  // Past the 3 s settle time and the first retry.
  await page.waitForTimeout(5000);
  expect(await page.evaluate(() => (window as unknown as { bannerSeen: boolean }).bannerSeen)).toBe(false);
});

test('the reconnect banner shows when the stream is down', async ({ page }) => {
  await page.route('**/api/events**', (route) => route.abort());
  await page.addInitScript(() => {
    // The shared worker's requests are not routed; use the page's own stream.
    localStorage.setItem('rt.events.worker-broken-at', String(Date.now()));
  });
  await page.goto(env.server.url);
  // Attached, not visible: on a phone the chat list covers it.
  await expect(page.locator('.conn')).toBeAttached({ timeout: 10_000 });
});

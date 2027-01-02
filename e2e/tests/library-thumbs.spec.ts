// SPDX-License-Identifier: AGPL-3.0-or-later

// Card library thumbnails (#440): the grid asks for the small `list` size, every
// picture stays within a byte budget, and a fast scroll to the end leaves no
// blank tile once the pictures arrive. Desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('library-thumbs', { cards: 40, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const BUDGET = 16 * 1024;

// Body reads are started from a listener nothing awaits, so a read still open when the
// test ends fails it with "response.body: Test ended". Keep every read and let the
// test wait for them with `settled()` before it finishes.
async function openLibrary(
  page: Page,
): Promise<{ sizes: string[]; settled: () => Promise<void> }> {
  const sizes: string[] = [];
  const reads: Promise<void>[] = [];
  page.on('response', (res) => {
    if (res.url().includes('/api/images/') && /\/(list|medium|small)$/.test(res.url())) {
      reads.push(
        (async () => {
          sizes.push(`${res.url().split('/').pop()}:${(await res.body()).length}`);
        })(),
      );
    }
  });
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await expect(page.locator('.grid .open img').first()).toBeVisible();
  return { sizes, settled: async () => void (await Promise.all(reads)) };
}

for (const [name, viewport] of [
  ['desktop', { width: 1280, height: 800 }],
  ['phone', { width: 390, height: 844 }],
] as const) {
  test.describe(name, () => {
    test.use({ viewport });

    test('the grid loads small list thumbnails within budget', async ({ page }) => {
      const { sizes: got, settled } = await openLibrary(page);
      await settled();
      const grid = got.filter((g) => g.startsWith('list:'));
      expect(grid.length).toBeGreaterThan(0);
      // The chat list's own avatars use the small size; the grid never asks for medium.
      expect(got.some((g) => g.startsWith('medium:'))).toBe(false);
      for (const g of grid) expect(Number(g.split(':')[1])).toBeLessThan(BUDGET);
    });

    test('a fast scroll to the bottom shows no blank tile', async ({ page }) => {
      const { settled } = await openLibrary(page);
      const scroller = page.locator('.grid .vl');
      await scroller.evaluate((el) => {
        el.scrollTop = el.scrollHeight;
      });
      await expect(page.locator('.grid .open').last()).toBeVisible();
      await expect
        .poll(() =>
          page.locator('.grid .open img').evaluateAll((imgs) =>
            (imgs as HTMLImageElement[]).every((i) => i.complete && i.naturalWidth > 0),
          ),
        )
        .toBe(true);
      await settled();
    });
  });
}

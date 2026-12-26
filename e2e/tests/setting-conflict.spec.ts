// SPDX-License-Identifier: AGPL-3.0-or-later

// Saving one setting from two windows at once (#750).

import { expect, test, type BrowserContext, type Page, type Route } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('setting-conflict', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const toasts = (page: Page) => page.locator('.toast');

test('two windows that open together show no conflict message', async ({ browser }) => {
  // Each page saves its clock offset on load. Neither save goes out until
  // both pages have one, so both start from the same revision.
  const held: Route[] = [];
  let bothHeld!: () => void;
  const both = new Promise<void>((r) => (bothHeld = r));
  const contexts: BrowserContext[] = [];
  const pages: Page[] = [];
  for (const timezoneId of ['America/Denver', 'Asia/Tokyo']) {
    const ctx = await browser.newContext({ timezoneId, serviceWorkers: 'block' });
    contexts.push(ctx);
    await ctx.route('**/api/settings', async (route) => {
      if (route.request().method() !== 'POST') return route.fallback();
      held.push(route);
      if (held.length === 2) bothHeld();
    });
    const page = await ctx.newPage();
    pages.push(page);
    await page.goto(env.server.url);
  }
  await both;

  const [first, second] = pages as [Page, Page];
  const answer = (page: Page) => page.waitForResponse((r) => r.url().endsWith('/api/settings') && r.request().method() === 'POST');
  const saved = answer(first);
  const refused = answer(second);
  const routeOf = (page: Page) => held.find((r) => r.request().frame().page() === page)!;
  await routeOf(first).continue();
  expect((await saved).status()).toBe(200);
  const reloaded = second.waitForResponse((r) => r.url().includes('/api/settings?scope=user') && r.request().method() === 'GET');
  await routeOf(second).continue();
  expect((await refused).status()).toBe(409);
  await reloaded;

  // Counted once: toHaveCount(0) would wait until a message closed by itself.
  await second.waitForTimeout(500);
  expect(await toasts(second).count()).toBe(0);
  expect(await toasts(first).count()).toBe(0);
  for (const ctx of contexts) await ctx.close();
});

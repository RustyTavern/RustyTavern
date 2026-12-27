// SPDX-License-Identifier: AGPL-3.0-or-later

// Quitting the server while the app is open in a browser (#607).

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, startServer } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('quit', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('Ctrl+C ends the server at once with the app open, and the page reconnects to the next start', async ({ page }) => {
  await page.goto(env.server.url);
  await expect(page.getByRole('button', { name: 'Settings', exact: true })).toBeVisible();
  // The page's own stream opens at some point; this one is open for certain.
  await page.evaluate(
    () =>
      new Promise<void>((ok) => {
        const stream = new EventSource('/api/events?since=0');
        stream.onopen = () => ok();
        stream.onerror = () => stream.close();
      }),
  );

  const asked = Date.now();
  await env.server.stop('SIGINT');
  // Under the 5 seconds that requests which never finish are given.
  expect(Date.now() - asked).toBeLessThan(4000);

  const banner = page.getByText(/Reconnecting/);
  await expect(banner).toBeVisible();
  env.server = await startServer({ dataDir: env.dataDir, port: env.server.port });
  await expect(banner).toHaveCount(0, { timeout: 40_000 });
});

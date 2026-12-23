// SPDX-License-Identifier: AGPL-3.0-or-later

// The app shell: the message box and the reconnect banner (#357, #358).
// Runs at desktop width and on a phone (playwright.config.ts).

import { createServer, request, type Server } from 'node:http';
import type { Socket } from 'node:net';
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
test('the message box fits a draft restored into a hidden tab', { tag: '@phone' }, async ({ page }) => {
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
test('no reconnect banner on load while the server is up', { tag: '@phone' }, async ({ page }) => {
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

// #495: a stream that drops and comes back within a moment (here the
// `online` event, which replaces the stream at once) flashed the banner for a
// few frames, too fast to read.
test('no reconnect banner when the stream is replaced at once', { tag: '@phone' }, async ({ page }) => {
  await page.addInitScript(() => {
    const w = window as unknown as { bannerSeen: boolean };
    w.bannerSeen = false;
    new MutationObserver(() => {
      if (document.querySelector('.conn')) w.bannerSeen = true;
    }).observe(document, { subtree: true, childList: true });
  });
  await page.goto(env.server.url);
  await expect(page.locator('.list .row').first()).toBeVisible();
  // Past the 3 s settle time, so a banner would show at once before the fix.
  await page.waitForTimeout(3500);
  for (let i = 0; i < 3; i++) {
    await page.evaluate(() => dispatchEvent(new Event('online')));
    await page.waitForTimeout(300);
  }
  await page.waitForTimeout(1500);
  expect(await page.evaluate(() => (window as unknown as { bannerSeen: boolean }).bannerSeen)).toBe(false);
});

// #437: some proxies and tunnels hold a response until its first body bytes,
// so a stream that only sent headers never opened and the banner showed on
// every load. This proxy does the same.
test('no reconnect banner behind a proxy that holds responses until body bytes', { tag: '@phone' }, async ({ page }) => {
  const target = new URL(env.server.url);
  const sockets = new Set<Socket>();
  const proxy: Server = createServer((req, res) => {
    const up = request({ host: target.hostname, port: target.port, path: req.url, method: req.method, headers: req.headers }, (r) => {
      if (!req.url?.startsWith('/api/events')) {
        res.writeHead(r.statusCode ?? 502, r.headers);
        r.pipe(res);
        return;
      }
      let sent = false;
      r.on('data', (chunk) => {
        if (!sent) {
          res.writeHead(r.statusCode ?? 502, r.headers);
          sent = true;
        }
        res.write(chunk);
      });
      r.on('end', () => res.end());
      r.on('error', () => res.destroy());
    });
    // A page that reloads or closes aborts its requests mid-flight. Every
    // stream here needs an error handler or the abort ends the test process.
    up.on('error', () => res.destroy());
    req.on('error', () => up.destroy());
    res.on('error', () => up.destroy());
    req.pipe(up);
    res.on('close', () => up.destroy());
  });
  proxy.on('connection', (socket) => {
    sockets.add(socket);
    socket.on('close', () => sockets.delete(socket));
    socket.on('error', () => socket.destroy());
  });
  proxy.on('clientError', (_err, socket) => socket.destroy());
  await new Promise<void>((ok) => proxy.listen(0, '127.0.0.1', ok));
  try {
    const port = (proxy.address() as { port: number }).port;
    await page.addInitScript(() => {
      // The shared worker's stream is not what this checks.
      localStorage.setItem('rt.events.worker-broken-at', String(Date.now()));
      const w = window as unknown as { bannerSeen: boolean };
      w.bannerSeen = false;
      new MutationObserver(() => {
        if (document.querySelector('.conn')) w.bannerSeen = true;
      }).observe(document, { subtree: true, childList: true });
    });
    // The first load saves the time zone, an event that would open the
    // stream by itself. Later loads have nothing to say.
    await page.goto(`http://127.0.0.1:${port}`);
    await expect(page.locator('.list .row').first()).toBeAttached();
    // The init script resets the flag on the reload, so no pause is needed.
    await page.reload();
    await expect(page.locator('.list .row').first()).toBeAttached();
    await page.waitForTimeout(5000);
    expect(await page.evaluate(() => (window as unknown as { bannerSeen: boolean }).bannerSeen)).toBe(false);
  } finally {
    // Close our sockets and wait, so none outlives the test.
    for (const socket of sockets) socket.destroy();
    await new Promise<void>((done) => proxy.close(() => done()));
  }
});

test('the reconnect banner shows when the stream is down', { tag: '@phone' }, async ({ page }) => {
  await page.route('**/api/events**', (route) => route.abort());
  await page.addInitScript(() => {
    // The shared worker's requests are not routed; use the page's own stream.
    localStorage.setItem('rt.events.worker-broken-at', String(Date.now()));
  });
  await page.goto(env.server.url);
  // Attached, not visible: on a phone the chat list covers it.
  await expect(page.locator('.conn')).toBeAttached({ timeout: 10_000 });
});

// Desktop window keys: a browser keeps Ctrl+W and Ctrl+Tab, so the test sends
// them to the page the way the desktop webview does.
test('Ctrl+Tab steps through tabs, Ctrl+W closes one, Ctrl+Shift+W closes all', { tag: '@phone' }, async ({ page }, info) => {
  test.skip(info.project.name === 'phone', 'desktop keys');
  await page.goto(env.server.url);
  await openChat(page, 0);
  await openChat(page, 1);
  await openChat(page, 2);
  const tabs = page.locator('[role="tablist"] [role="tab"]');
  await expect(tabs).toHaveCount(3);
  const selected = () => tabs.evaluateAll((els) => els.findIndex((e) => e.getAttribute('aria-selected') === 'true'));
  const start = await selected();
  await page.keyboard.press('Control+Tab');
  expect(await selected()).toBe((start + 1) % 3);
  await page.keyboard.press('Control+Shift+Tab');
  expect(await selected()).toBe(start);
  await page.keyboard.press('Control+w');
  await expect(tabs).toHaveCount(2);
  await page.keyboard.press('Control+Shift+W');
  await expect(tabs).toHaveCount(0);
});

test('the Tags icon in the page links opens the tag manager', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  // The phone shows the bottom bar; the desktop the links under the chat list.
  const tags = page.getByRole('navigation', { name: 'Pages' }).getByRole('button', { name: 'Tags' }).last();
  await expect(tags).toBeVisible();
  await expect(tags).toHaveText('');
  await tags.click();
  await expect(page.getByRole('heading', { name: 'Tags' }).first()).toBeVisible();
});

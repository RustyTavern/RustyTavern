// SPDX-License-Identifier: AGPL-3.0-or-later

// A phone locked for a while drops the event stream. When the page comes
// back it replaces the stream at once and the reconnect banner clears (#465).
// Runs at desktop width and on a phone (playwright.config.ts).

import { createServer, request, type IncomingMessage, type Server, type ServerResponse } from 'node:http';
import type { Socket } from 'node:net';
import { expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('resume', { cards: 2, chats: 2, quickReplies: false });
  model = await startFakeModel({ kind: 'openai', reply: 'All quiet here.' });
  const url = `${model.url}/v1`;
  await env.api.post('/api/endpoints/approve', { url });
  await env.api.post('/api/connections', { url, kind: 'openai_chat' });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

// A proxy in front of the server whose event streams can be cut and then held
// open without an answer, the way a half-open phone connection behaves.
async function flakyProxy() {
  const target = new URL(env.server.url);
  const sockets = new Set<Socket>();
  const held = new Set<ServerResponse>();
  const live = new Set<() => void>();
  const state = { hold: false };
  const proxy: Server = createServer((req: IncomingMessage, res: ServerResponse) => {
    if (req.url?.startsWith('/api/events') && state.hold) {
      held.add(res);
      res.on('close', () => held.delete(res));
      return;
    }
    const up = request({ host: target.hostname, port: target.port, path: req.url, method: req.method, headers: req.headers }, (r) => {
      res.writeHead(r.statusCode ?? 502, r.headers);
      r.pipe(res);
      r.on('error', () => res.destroy());
    });
    if (req.url?.startsWith('/api/events')) live.add(() => up.destroy());
    up.on('error', () => res.destroy());
    req.on('error', () => up.destroy());
    res.on('error', () => up.destroy());
    res.on('close', () => up.destroy());
    req.pipe(up);
  });
  proxy.on('connection', (s) => {
    sockets.add(s);
    s.on('close', () => sockets.delete(s));
    s.on('error', () => s.destroy());
  });
  proxy.on('clientError', (_e, s) => s.destroy());
  await new Promise<void>((ok) => proxy.listen(0, '127.0.0.1', ok));
  return {
    url: `http://127.0.0.1:${(proxy.address() as { port: number }).port}`,
    /** Cuts every open stream and answers new ones with silence. */
    drop() {
      state.hold = true;
      live.forEach((f) => f());
      live.clear();
    },
    /** New streams work again; the held ones stay stuck, as a dead socket does. */
    heal() {
      state.hold = false;
    },
    async close() {
      for (const r of held) r.destroy();
      for (const s of sockets) s.destroy();
      await new Promise<void>((done) => proxy.close(() => done()));
    },
  };
}

test('the reconnect banner clears when the page comes back after a dropped stream', { tag: '@phone' }, async ({ page }) => {
  const p = await flakyProxy();
  try {
    await page.addInitScript(() => {
      // The page's own stream is what goes through the proxy.
      localStorage.setItem('rt.events.worker-broken-at', String(Date.now()));
    });
    await page.goto(p.url);
    await expect(page.locator('.list .row').first()).toBeAttached();
    await expect(page.locator('.conn')).toHaveCount(0);

    // Lock: the page is hidden and the stream dies.
    await page.evaluate(() => {
      Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    p.drop();
    await expect(page.locator('.conn')).toBeAttached({ timeout: 15_000 });
    // A banner stays up at least 2.5 s so it can be read (#495); let that pass
    // so the check below measures only how fast the stream comes back.
    await page.waitForTimeout(2500);

    // Unlock: the network works, the page is shown again.
    p.heal();
    await page.evaluate(() => {
      Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    // The browser's own retry takes about 3 s; the page must not wait for it.
    await expect(page.locator('.conn')).toHaveCount(0, { timeout: 1500 });
  } finally {
    await p.close();
  }
});

// #736: every reply that finished while the page slept got its own notice, and
// together they covered a phone's screen.
test('replies missed while the page slept show one notice', { tag: '@phone' }, async ({ page }) => {
  const p = await flakyProxy();
  try {
    await page.addInitScript(() => localStorage.setItem('rt.events.worker-broken-at', String(Date.now())));
    await page.goto(p.url);
    await expect(page.locator('.list .row')).toHaveCount(2);
    await expect(page.locator('.conn')).toHaveCount(0);
    await page.evaluate(() => {
      Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    p.drop();
    await expect(page.locator('.conn')).toBeAttached({ timeout: 15_000 });

    // Another device gets three replies in each chat.
    const { chats } = await env.api.get<{ chats: { id: number }[] }>('/api/chats/index');
    for (let i = 0; i < 3; i++) {
      for (const c of chats) {
        const g = await env.api.post<any>(`/api/chats/${c.id}/generate`, { kind: 'new' });
        await expect.poll(async () => (await env.api.get<{ status: string }>(`/api/generations/${g.id ?? g.generation?.id}`)).status).toBe('done');
      }
    }
    await expect(page.locator('.toast')).toHaveCount(0);

    p.heal();
    await page.evaluate(() => {
      Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await expect(page.locator('.toast')).toHaveText(['New replies in 2 chats']);
    await expect(page.locator('.list .row .new')).toHaveCount(2);
  } finally {
    await p.close();
  }
});

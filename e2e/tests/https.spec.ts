// SPDX-License-Identifier: AGPL-3.0-or-later

// Runbook part H without Tailscale or Caddy: HTTPS with a self-signed
// certificate, a proxy that RustyTavern trusts, and the refusal of proxied
// requests to the passwordless account (#337). Tailscale Serve on a real
// phone stays a manual check.

import { execFileSync } from 'node:child_process';
import { join } from 'node:path';
import { type Browser, type Page, expect, test } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, scratch, startServer } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

const PASSWORD = 'e2e-https-password';

let model: FakeModel;

test.beforeAll(async () => {
  model = await startFakeModel({ kind: 'kobold', reply: 'Over the wire, one word at a time.', delayMs: 120 });
});

test.afterAll(async () => {
  await model?.close();
  cleanScratch();
});

function selfSigned(): { cert: string; key: string } {
  const dir = scratch('tls');
  const cert = join(dir, 'cert.pem');
  const key = join(dir, 'key.pem');
  execFileSync('openssl', [
    'req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1', '-nodes',
    '-keyout', key, '-out', cert, '-days', '1', '-subj', '/CN=localhost',
    '-addext', 'subjectAltName=IP:127.0.0.1,DNS:localhost',
  ], { stdio: 'pipe' });
  return { cert, key };
}

async function login(page: Page, url: string) {
  await page.goto(url);
  await page.getByLabel('Name').fill('default');
  await page.getByLabel('Password').fill(PASSWORD);
  await page.getByRole('button', { name: 'Log in' }).click();
  await expect(page.getByRole('button', { name: 'Settings', exact: true })).toBeVisible();
}

/** Logs in, sends a message in one tab, and checks it streams there and shows in a second tab. */
async function streamsAndSyncs(browser: Browser, env: Env, contextOptions: Parameters<Browser['newContext']>[0] = {}) {
  const context = await browser.newContext({ ignoreHTTPSErrors: true, ...contextOptions });
  const one = await context.newPage();
  await login(one, env.server.url);
  const cookie = (await context.cookies()).find((c) => c.name === 'rt_session');
  expect(cookie, 'the session cookie').toBeTruthy();
  expect(cookie!.secure).toBe(true);
  expect(cookie!.httpOnly).toBe(true);

  // Add a backend with this session. The browser's request client, because
  // it accepts the self-signed certificate.
  for (const [path, data] of [
    ['/api/endpoints/approve', { op_id: opId(), url: model.url }],
    ['/api/connections', { op_id: opId(), url: model.url }],
  ] as const) {
    // The cookie by hand: behind the proxy it is Secure on a plain http URL,
    // which only a real browser page sends.
    const res = await context.request.post(`${env.server.url}${path}`, {
      data,
      headers: { 'x-rt-csrf': '1', cookie: `rt_session=${cookie!.value}` },
    });
    expect(res.status(), await res.text()).toBe(200);
  }

  const two = await context.newPage();
  await two.goto(env.server.url);
  for (const p of [one, two]) await p.locator('.list .row').filter({ hasText: 'Seed 000' }).click();

  const box = one.getByRole('textbox', { name: 'Message' });
  await box.fill('Are you there?');
  await box.press('Enter');
  await one.waitForFunction(() =>
    [...document.querySelectorAll('p')].some((p) => p.textContent!.startsWith('Over the wire') && !p.textContent!.endsWith('time.')),
  );
  // The other tab gets it over the event stream within a second.
  await expect(two.getByText('Are you there?', { exact: true })).toBeVisible({ timeout: 1_000 });
  await expect(two.getByText('Over the wire, one word at a time.', { exact: true })).toBeVisible();
  await context.close();
}

test.describe('HTTPS with a certificate', () => {
  test.describe.configure({ mode: 'serial' });
  let env: Env;

  test.beforeAll(async () => {
    const { cert, key } = selfSigned();
    env = await seededServer('tls', { cards: 1, chats: 1, quickReplies: false }, {
      password: PASSWORD,
      tls: true,
      args: ['--tls-cert', cert, '--tls-key', key],
    });
  });

  test.afterAll(async () => {
    await env?.server.stop();
  });

  test('login sets a Secure cookie, a reply streams, and a second tab sees the message', async ({ browser }) => {
    expect(env.server.url).toMatch(/^https:/);
    await streamsAndSyncs(browser, env);
  });
});

test.describe('Behind a trusted proxy', () => {
  test.describe.configure({ mode: 'serial' });
  let env: Env;

  test.beforeAll(async () => {
    env = await seededServer('proxy', { cards: 1, chats: 1, quickReplies: false }, { password: PASSWORD, args: ['--trust-proxy'] });
  });

  test.afterAll(async () => {
    await env?.server.stop();
  });

  test('--trust-proxy needs a password on every account', async () => {
    // A new data folder has the passwordless local account.
    await expect(startServer({ dataDir: scratch('proxy-open'), args: ['--trust-proxy'] })).rejects.toThrow(/no password/);
  });

  test('X-Forwarded-Proto https gives a Secure cookie; replies stream and tabs sync', async ({ browser }) => {
    await streamsAndSyncs(browser, env, { extraHTTPHeaders: { 'X-Forwarded-Proto': 'https', 'X-Forwarded-For': '203.0.113.7' } });
  });
});

test.describe('Passwordless account on localhost', () => {
  test.describe.configure({ mode: 'serial' });
  let env: Env;

  test.beforeAll(async () => {
    env = await seededServer('open', { cards: 1, chats: 1, quickReplies: false });
  });

  test.afterAll(async () => {
    await env?.server.stop();
  });

  test('answers plain requests, and refuses any that came through a proxy (#337)', async () => {
    expect((await env.api.get('/api/auth/me')).handle).toBe('default');
    for (const header of ['X-Forwarded-For', 'X-Forwarded-Proto', 'Forwarded', 'X-Real-IP']) {
      const res = await env.api.raw('GET', '/api/auth/me', undefined, { [header]: header === 'X-Forwarded-Proto' ? 'https' : '203.0.113.7' });
      expect(res.status, header).toBe(401);
      const body = await res.json();
      expect(body.error, header).toBe('proxy_untrusted');
      expect(body.message).toContain('--trust-proxy');
      expect(body.message).toContain('user passwd');
    }
  });

  test('a browser behind a proxy gets the login screen with the note, never the app', async ({ browser }) => {
    const context = await browser.newContext({ extraHTTPHeaders: { 'X-Forwarded-For': '203.0.113.7' } });
    const page = await context.newPage();
    await page.goto(env.server.url);
    await expect(page.getByRole('button', { name: 'Log in' })).toBeVisible();
    await expect(page.getByText(/--trust-proxy/)).toBeVisible();
    await expect(page.getByText('Seed 000')).toHaveCount(0);
    await context.close();
  });

  test('the Paired devices page explains how to listen on the network, with no QR code', async ({ page }) => {
    await page.goto(env.server.url);
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await page.getByRole('button', { name: 'Paired devices…' }).click();
    await expect(page.getByRole('heading', { name: 'A phone cannot reach RustyTavern yet' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Pair a phone' })).toHaveCount(0);
    await expect(page.getByRole('img', { name: 'QR code with the pairing link' })).toHaveCount(0);
  });
});

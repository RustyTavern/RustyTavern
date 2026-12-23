// SPDX-License-Identifier: AGPL-3.0-or-later

// The session cookie is SameSite=Strict. A link on another site must still
// open RustyTavern signed in.

import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('session-link', { cards: 1, chats: 1, quickReplies: false }, { password: 'a long password', host: '0.0.0.0' });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('a link on another site opens it signed in', async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByLabel(/name/i).first().fill('default');
  await page.getByLabel(/password/i).first().fill('a long password');
  await page.getByRole('button', { name: /log in|sign in/i }).click();
  await expect(page.getByRole('button', { name: 'Settings', exact: true }).first()).toBeVisible();
  const [cookie] = await page.context().cookies();
  expect(cookie).toMatchObject({ sameSite: 'Strict', httpOnly: true });

  const site = createServer((_, res) => res.writeHead(200, { 'content-type': 'text/html' }).end(`<a href="${env.server.url}">open</a>`));
  await new Promise<void>((ok) => site.listen(0, ok));
  try {
    // `localhost` and `127.0.0.1` are different sites to the browser.
    await page.goto(`http://localhost:${(site.address() as AddressInfo).port}`);
    await page.getByRole('link', { name: 'open' }).click();
    await expect(page.getByRole('button', { name: 'Settings', exact: true }).first()).toBeVisible();
  } finally {
    site.close();
  }
});

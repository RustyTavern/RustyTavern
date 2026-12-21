// SPDX-License-Identifier: AGPL-3.0-or-later

// Runbook part G without the camera: pairing a second browser by the link
// in the QR code. The phone is a second browser context with a phone's
// screen; the real camera scan stays a manual check.

import { devices, expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

const PASSWORD = 'e2e-pairing-password';
let env: Env;

test.beforeAll(async () => {
  env = await seededServer('pair', { cards: 2, chats: 1, quickReplies: false }, { host: '0.0.0.0', password: PASSWORD });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('pairing a phone by the QR link signs it in once, and unpairing signs it out', async ({ browser }) => {
  const desktop = await browser.newContext();
  const page = await desktop.newPage();
  await page.goto(env.server.url);
  await page.getByLabel('Name').fill('default');
  await page.getByLabel('Password').fill(PASSWORD);
  await page.getByRole('button', { name: 'Log in' }).click();
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Paired devices…' }).click();
  await page.getByRole('button', { name: 'Pair a phone' }).click();

  await expect(page.getByRole('img', { name: 'QR code with the pairing link' })).toBeVisible();
  const address = await page.getByLabel('Address the phone will open').inputValue();
  expect(address).toMatch(new RegExp(`^http://(?!127\\.|localhost)[^/]+:${env.server.port}$`));
  const link = (await page.locator('code.link').textContent())!.trim();
  expect(link).toMatch(new RegExp(`^${address.replace(/[.]/g, '\\.')}/#/pair/[A-Za-z0-9_-]+$`));
  // Open it on this machine: the LAN address may not route from a runner.
  const local = link.replace(address, env.server.url);

  const phone = await browser.newContext({ ...devices['Pixel 7'] });
  const phonePage = await phone.newPage();
  await phonePage.goto(local);
  await expect(phonePage.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first()).toBeVisible();
  await expect(phonePage.getByRole('button', { name: 'Log in' })).toHaveCount(0);
  expect((await (await phone.request.get(`${env.server.url}/api/auth/me`)).json()).handle).toBe('default');

  // The desktop sees the phone arrive and closes the code by itself.
  await expect(page.getByRole('img', { name: 'QR code with the pairing link' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Unpair' })).toHaveCount(1);
  await expect(page.getByText(/Android phone/).first()).toBeVisible();

  // The same code again, from another device: refused.
  const second = await browser.newContext();
  const secondPage = await second.newPage();
  await secondPage.goto(local);
  await expect(secondPage.getByText(/used|new code/i).first()).toBeVisible();
  expect((await second.request.get(`${env.server.url}/api/auth/me`)).status()).toBe(401);

  // Unpair from the desktop: the phone's next action lands on the login screen.
  await page.getByRole('button', { name: 'Unpair' }).click();
  const confirm = page.getByRole('alertdialog');
  if (await confirm.count()) await confirm.getByRole('button', { name: /Unpair/ }).click();
  await expect(page.getByRole('button', { name: 'Unpair' })).toHaveCount(0);
  await phonePage.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await expect(phonePage.getByRole('button', { name: 'Log in' })).toBeVisible();
  expect((await phone.request.get(`${env.server.url}/api/auth/me`)).status()).toBe(401);

  await Promise.all([desktop.close(), phone.close(), second.close()]);
});

test('the pairing page offers every address on the computer, home network first', async ({ browser }) => {
  // The addresses come from the machine's adapters, so the answer is fixed
  // here to look like a Windows PC with Wi-Fi, Tailscale and WSL.
  const ctx = await browser.newContext();
  const page = await ctx.newPage();
  const port = env.server.port;
  const addresses = [
    { url: `http://192.168.1.20:${port}`, interface: 'Wi-Fi', kind: 'lan' },
    { url: `http://100.101.1.2:${port}`, interface: 'Tailscale', kind: 'vpn' },
    { url: `http://172.28.80.1:${port}`, interface: 'vEthernet (WSL)', kind: 'virtual' },
  ];
  await page.route('**/api/devices/pair', async (route) => {
    const res = await route.fetch();
    const body = await res.json();
    body.reach = { loopback_only: false, origins: addresses.map((a) => a.url), addresses };
    await route.fulfill({ response: res, json: body });
  });
  await page.goto(env.server.url);
  await page.getByLabel('Name').fill('default');
  await page.getByLabel('Password').fill(PASSWORD);
  await page.getByRole('button', { name: 'Log in' }).click();
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Paired devices…' }).click();
  await page.getByRole('button', { name: 'Pair a phone' }).click();

  const field = page.getByLabel('Address the phone will open');
  await expect(field).toHaveValue(addresses[0]!.url);
  const list = page.getByRole('group', { name: 'Addresses on this computer' });
  await expect(list.getByRole('button')).toHaveCount(3);
  await expect(list.getByRole('button', { name: /Wi-Fi, home network/ })).toHaveAttribute('aria-pressed', 'true');
  await expect(list.getByRole('button', { name: /a phone cannot open it/ })).toBeVisible();

  await list.getByRole('button', { name: /Tailscale/ }).click();
  await expect(field).toHaveValue(addresses[1]!.url);
  await expect(page.locator('code.link')).toContainText(`${addresses[1]!.url}/#/pair/`);
  await expect(page.getByText(/times out, pick the next address/)).toBeVisible();
  await ctx.close();
});

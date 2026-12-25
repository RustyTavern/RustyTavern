// SPDX-License-Identifier: AGPL-3.0-or-later

// Using the desktop window with a server on another computer (#727). CI runs
// the server-only build, which has no window, so the program behind the page
// is played by `program`. The real one is tested in rt-server's connect.rs
// and desktop.rs.

import { expect, test, type Page } from '@playwright/test';
import { type Server, cleanScratch, scratch, startServer } from '../lib/server.ts';
import { openSettings as openSettingsPage } from '../lib/settings.ts';

let server: Server;

test.beforeAll(async () => {
  server = await startServer({ dataDir: scratch('choose-server') });
});
test.afterAll(async () => {
  await server?.stop();
  cleanScratch();
});

type Answer = { status: number; json?: unknown };

/** Answers for the program, and records what the page asked of it. */
async function program(page: Page, status: unknown, answers: Record<string, Answer> = {}) {
  const asked: { path: string; token: string | undefined; body: unknown }[] = [];
  await page.route('**/api/connect{,/*}', async (route) => {
    const req = route.request();
    const path = new URL(req.url()).pathname.replace('/api/connect', '');
    if (path === '') return route.fulfill({ json: status });
    asked.push({ path, token: req.headers()['x-rt-connect-token'], body: req.postDataJSON() });
    return route.fulfill(answers[path] ?? { status: 204 });
  });
  await page.goto(`${server.url}/connect.html#secret`);
  return asked;
}

const address = (page: Page) => page.getByLabel('Server address');
const connect = (page: Page) => page.getByRole('button', { name: 'Connect', exact: true });

test('an address is sent to the program, and a refused one can be corrected', async ({ page }) => {
  const answers: Record<string, Answer> = {
    '/server': { status: 422, json: { code: 'redirected', address: 'http://tavern.example', to: 'https://tavern.example' } },
  };
  const asked = await program(page, { address: null, using: 'local', problem: null }, answers);

  await expect(page.getByRole('button', { name: 'Go back to this computer' })).toBeVisible();
  await address(page).fill('http://tavern.example');
  await expect(page.getByText('This address is not encrypted')).toBeVisible();
  await connect(page).click();
  await expect(page.getByRole('alert')).toContainText('http://tavern.example sends visitors to https://tavern.example.');

  answers['/server'] = { status: 204 };
  await address(page).fill('https://tavern.example');
  await expect(page.getByText('This address is not encrypted')).toHaveCount(0);
  await connect(page).click();
  // The window moves on by itself; until then nothing can be pressed twice.
  await expect(page.getByRole('button', { name: 'Connecting…' })).toBeDisabled();
  expect(asked).toEqual([
    { path: '/server', token: 'secret', body: { address: 'http://tavern.example' } },
    { path: '/server', token: 'secret', body: { address: 'https://tavern.example' } },
  ]);
});

test('a saved server that is gone shows why, and this computer can be used instead', async ({ page }) => {
  const at = 'http://192.168.1.20:8800';
  const asked = await program(page, { address: at, using: 'remote', problem: { code: 'unreachable', address: at } });
  await expect(page.getByRole('alert')).toContainText(`Nothing answered at ${at}.`);
  await expect(address(page)).toHaveValue(at);
  await page.getByRole('button', { name: 'Use this computer' }).click();
  await expect(page.getByRole('button', { name: 'Starting…' })).toBeDisabled();
  expect(asked.map((a) => a.path)).toEqual(['/local']);
});

test('Settings offers another server only inside the window', async ({ page }) => {
  const openSettings = async (query: string, name: string) => {
    await page.goto(server.url + query);
    await openSettingsPage(page, name);
  };
  const change = page.getByRole('link', { name: 'Change server…' });
  const engine = page.getByRole('heading', { name: 'Desktop window' });

  await openSettings('/', 'Server');
  await expect(page.getByRole('heading', { name: 'Accounts' })).toBeVisible();
  await expect(change).toHaveCount(0);

  await openSettings('/?window=system', 'Server');
  await expect(page.getByText("This window shows this computer's own server.")).toBeVisible();
  await expect(change).toHaveAttribute('href', 'rustytavern:choose-server');
  await openSettingsPage(page, 'Tabs and notifications');
  await expect(engine).toBeVisible();

  // From another computer: the engine setting is this server's computer's.
  await openSettings('/?window=remote', 'Server');
  await expect(page.getByText(`This window is connected to ${new URL(server.url).host}.`)).toBeVisible();
  await expect(change).toBeVisible();
  await openSettingsPage(page, 'Tabs and notifications');
  await expect(page.getByRole('heading', { name: 'New replies' })).toBeVisible();
  await expect(engine).toHaveCount(0);
});

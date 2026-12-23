// SPDX-License-Identifier: AGPL-3.0-or-later

// The desktop window's engine setting (issue #236). The window opens the app
// with ?window=<engine>; a browser never does, so it never shows the choice.
//
// CI runs these against the server-only build, which has no window and so
// reports no Servo and no override. `facts` fills those in; the setting, its
// revision and what the next start reads come from the real server. The order
// of flag, variable and setting is tested in rt-server's desktop.rs.

import { expect, test, type Page } from '@playwright/test';
import { type Server, cleanScratch, scratch, startServer } from '../lib/server.ts';

let server: Server | undefined;

test.afterEach(async () => {
  await server?.stop();
  server = undefined;
});
test.afterAll(cleanScratch);

/** Overrides what the server says about this computer's window. */
async function facts(page: Page, known: { servo_installed: boolean; override: { engine: string; source: string } | null }) {
  await page.unrouteAll();
  await page.route('**/api/admin/window', async (route) => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...(await response.json()), ...known } });
  });
}

async function openSettings(page: Page, query: string) {
  await page.goto(server!.url + query);
  await page.getByRole('button', { name: 'Settings' }).first().click();
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
}

const servo = (page: Page) => page.getByLabel('Built-in engine (Servo)');
const system = (page: Page) => page.getByLabel("System engine (this computer's web view)");

test('the choice is saved, asks for a restart and is used by the next start', async ({ page }) => {
  const dataDir = scratch('window-engine');
  server = await startServer({ dataDir });
  await facts(page, { servo_installed: true, override: null });

  await openSettings(page, '/');
  await expect(page.getByRole('heading', { name: 'Tabs' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Desktop window' })).toHaveCount(0);

  await openSettings(page, '/?window=servo');
  await expect(servo(page)).toBeChecked();
  await expect(page.getByText('Restart needed')).toHaveCount(0);
  await system(page).click();
  await expect(page.getByText('Window engine saved.')).toBeVisible();
  await expect(page.getByText('Restart needed')).toBeVisible();
  await expect(system(page)).toBeChecked();

  await server.stop();
  server = await startServer({ dataDir });
  await openSettings(page, '/?window=system');
  await expect(system(page)).toBeChecked();
  await expect(page.getByText('Restart needed')).toHaveCount(0);

  // Servo is chosen but the window fell back: the choice stays.
  await servo(page).click();
  await expect(page.getByText('Restart needed')).toBeVisible();
  await server.stop();
  server = await startServer({ dataDir });
  await openSettings(page, '/?window=system');
  await expect(servo(page)).toBeChecked();
  await expect(page.getByText('The built-in engine could not start')).toBeVisible();
});

test('the page says why the choice is not in use', async ({ page }) => {
  server = await startServer({ dataDir: scratch('window-notes') });

  await facts(page, { servo_installed: true, override: { engine: 'system', source: 'variable' } });
  await openSettings(page, '/?window=system');
  await expect(page.getByText('The RUSTYTAVERN_WEBVIEW variable is set to system')).toBeVisible();

  await facts(page, { servo_installed: true, override: { engine: 'servo', source: 'flag' } });
  await openSettings(page, '/?window=servo');
  await expect(page.getByText('RustyTavern was started with --webview=servo')).toBeVisible();

  await facts(page, { servo_installed: false, override: null });
  await openSettings(page, '/?window=system');
  await expect(system(page)).toBeChecked();
  await servo(page).click();
  await expect(page.getByText('The built-in engine is not installed')).toBeVisible();
});

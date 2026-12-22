// SPDX-License-Identifier: AGPL-3.0-or-later

// The desktop window's engine setting (issue #236). The window opens the app
// with ?window=<engine>; a browser never does, so it never shows the choice.

import { expect, test, type Page } from '@playwright/test';
import { chmodSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { type Server, cleanScratch, scratch, startServer } from '../lib/server.ts';

let server: Server | undefined;

test.afterEach(async () => {
  await server?.stop();
  server = undefined;
});
test.afterAll(cleanScratch);

/** A stand-in for the Servo program: installed is all the server checks. */
function servoHost(): string {
  const file = join(scratch('servo-host'), 'rustytavern-servo');
  writeFileSync(file, '');
  chmodSync(file, 0o755);
  return file;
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
  const env = { RUSTYTAVERN_SERVO_HOST: servoHost(), RUSTYTAVERN_WEBVIEW: undefined as unknown as string };
  server = await startServer({ dataDir, env });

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
  server = await startServer({ dataDir, env });
  await openSettings(page, '/?window=system');
  await expect(system(page)).toBeChecked();
  await expect(page.getByText('Restart needed')).toHaveCount(0);

  // Servo is chosen but the window fell back: the choice stays.
  await servo(page).click();
  await expect(page.getByText('Restart needed')).toBeVisible();
  await server.stop();
  server = await startServer({ dataDir, env });
  await openSettings(page, '/?window=system');
  await expect(servo(page)).toBeChecked();
  await expect(page.getByText('The built-in engine could not start')).toBeVisible();
});

test('the variable wins over the setting and the flag wins over the variable', async ({ page }) => {
  const dataDir = scratch('window-override');
  const env = { RUSTYTAVERN_WEBVIEW: 'system' };
  server = await startServer({ dataDir, env });
  await openSettings(page, '/?window=system');
  await expect(page.getByText('The RUSTYTAVERN_WEBVIEW variable is set to system')).toBeVisible();

  await server.stop();
  server = await startServer({ dataDir, env, args: ['--webview=servo'] });
  await openSettings(page, '/?window=servo');
  await expect(page.getByText('RustyTavern was started with --webview=servo')).toBeVisible();
});

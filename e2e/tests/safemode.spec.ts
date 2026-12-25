// SPDX-License-Identifier: AGPL-3.0-or-later

// Runbook part F: safe mode, asked for on the command line and after three
// starts in a row that never finished.

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { Api } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, startServer, until } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('safe', { cards: 2, chats: 1, quickReplies: false }, { args: ['--safe-mode'] });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const unfinished = (): number => JSON.parse(readFileSync(join(env.dataDir, 'start-state.json'), 'utf8')).unfinished_starts;
const banner = /Safe mode: extensions and custom CSS are off/;

test('--safe-mode turns it on, and an admin can turn it off from Settings', async ({ page }) => {
  expect((await env.api.get('/api/health')).safe_mode).toBe(true);
  expect(await env.api.get('/api/safe-mode')).toMatchObject({ active: true, reason: 'requested' });

  await page.goto(env.server.url);
  await expect(page.getByText(banner)).toBeVisible();
  // The banner leads to the switch.
  await page.getByRole('button', { name: 'Undo a recent settings change' }).click();
  await page.getByRole('button', { name: 'Turn off safe mode' }).click();
  await expect(page.getByText(/Safe mode is off/)).toBeVisible();
  await page.reload();
  await expect(page.getByRole('button', { name: 'Settings', exact: true })).toBeVisible();
  await expect(page.getByText(banner)).toHaveCount(0);
  expect((await env.api.get('/api/safe-mode')).active).toBe(false);
});

test('three starts that crash before anyone loads the page turn it on by itself, and one good start turns it off', async ({ page }) => {
  await env.server.stop();
  const port = env.server.port;
  for (let i = 0; i < 3; i++) {
    const s = await startServer({ dataDir: env.dataDir, port });
    await s.stop('SIGKILL');
  }
  expect(unfinished()).toBe(3);

  env.server = await startServer({ dataDir: env.dataDir, port });
  env.api = new Api(env.server.url);
  expect(await env.api.get('/api/safe-mode')).toMatchObject({ active: true, reason: 'failed_starts', failed_starts: 3 });

  await page.goto(env.server.url);
  await expect(page.getByText(/Safe mode: .* because RustyTavern failed to start several times/)).toBeVisible();
  // Loading the page made this start good, so the next is normal.
  await until('the start to be recorded as good', () => unfinished() === 0);
  await env.server.stop('SIGKILL');
  env.server = await startServer({ dataDir: env.dataDir, port });
  env.api = new Api(env.server.url);
  expect(await env.api.get('/api/safe-mode')).toMatchObject({ active: false, failed_starts: 0 });

  // Chats, characters and settings are all still there.
  expect(await env.api.get<any[]>('/api/chats')).toHaveLength(env.seeded.chats);
  expect((await env.api.get<any>('/api/characters')).characters).toHaveLength(env.seeded.cards);
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// Backup retention on the admin page (issue #424): the page shows the disk
// backups use, each setting saves on its own, and a smaller size limit
// removes the oldest backups at once while keeping the newest.

import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('backups', { cards: 2, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('backup settings save per key and the size limit removes old backups', async ({ page }) => {
  // Two old 1 MiB backups from before a bulk change, a year ago.
  const dir = path.join(env.dataDir, 'backups');
  fs.mkdirSync(dir, { recursive: true });
  const yearAgo = Date.now() - 365 * 24 * 60 * 60 * 1000;
  const old = [`cleanup-${yearAgo}.db`, `cleanup-${yearAgo + 1000}.db`];
  for (const f of old) fs.writeFileSync(path.join(dir, f), Buffer.alloc(1 << 20));

  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings' }).first().click();
  await page.getByRole('button', { name: 'Server administration' }).click();
  await expect(page.getByRole('heading', { name: 'Server administration' })).toBeVisible();

  const use = page.getByTestId('backup-use');
  await expect(use).toContainText('of 2.00 GB');
  await expect(use).toContainText(/Backups use [\d.]+ (MB|KB)/);

  const hourly = page.getByLabel('Hourly backups');
  await expect(hourly).toHaveValue('24');
  await hourly.fill('6');
  await hourly.press('Enter');
  await expect(page.getByText('Backup setting saved.')).toBeVisible();

  await page.getByRole('button', { name: 'Back up the database now' }).click();
  await expect(page.getByText(/Backup made: manual-/)).toBeVisible();

  // A limit below one old backup: both old ones go, the newest stays.
  const limit = page.getByLabel('Size limit in GB (0 for no limit)');
  await limit.fill('0.0005');
  await limit.press('Enter');
  await expect(page.getByText(/old backups? removed/)).toBeVisible();
  for (const f of old) expect(fs.existsSync(path.join(dir, f))).toBe(false);
  await expect(page.locator('.backups li').first()).toContainText('manual');

  await page.reload();
  await page.getByRole('button', { name: 'Settings' }).first().click();
  await page.getByRole('button', { name: 'Server administration' }).click();
  await expect(page.getByLabel('Hourly backups')).toHaveValue('6');
  await expect(page.getByLabel('Size limit in GB (0 for no limit)')).toHaveValue('0.0005');

  await page.getByLabel('Size limit in GB (0 for no limit)').fill('0');
  await page.getByLabel('Size limit in GB (0 for no limit)').press('Enter');
  await expect(page.getByTestId('backup-use')).toContainText('No size limit.');
});

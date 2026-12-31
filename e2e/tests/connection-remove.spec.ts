// SPDX-License-Identifier: AGPL-3.0-or-later

// Removing a connection from the Connections page (#1090).

import { expect, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('connection-remove', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Still here.', delayMs: 5 });
  await env.api.addConnection(model.url, { name: 'Alpha' });
  await env.api.addConnection(model.url, { name: 'Beta' });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function openConnections(page: Page) {
  await page.goto(env.server.url);
  await openSettings(page, 'Connections');
  await expect(row(page, 'Alpha')).toBeVisible();
}

// By the name alone: a row also names the others on its server.
const row = (page: Page, name: string) => page.locator('.cn li').filter({ has: page.locator('b', { hasText: name }) });
// Not the Remove next to the key.
const remove = (page: Page, name: string) => row(page, name).locator('.danger').click();

test('a key set on one connection counts for the other on the same server', async ({ page }) => {
  await openConnections(page);
  await expect(row(page, 'Alpha')).toContainText('Same server as Beta.');
  await expect(row(page, 'Beta')).toContainText('No API key');
  await row(page, 'Alpha').getByRole('button', { name: 'Add key' }).click();
  await page.getByLabel('New API key for Alpha').fill('sk-e2e');
  await page.getByRole('button', { name: 'Save key' }).click();
  await expect(row(page, 'Alpha')).toContainText('Key set');
  await expect(row(page, 'Beta')).toContainText('Key set');
});

test('Remove takes a connection off the list, and the trash can restore it', async ({ page }) => {
  await openConnections(page);
  await remove(page, 'Beta');
  await expect(row(page, 'Beta')).toHaveCount(0);
  await expect(row(page, 'Alpha')).toBeVisible();

  const [item] = await env.api.get('/api/trash');
  expect(item).toMatchObject({ kind: 'connection', name: 'Beta' });
  await env.api.post('/api/trash/restore', { kind: item.kind, id: item.id });
  await openConnections(page);
  await expect(row(page, 'Beta')).toBeVisible();
});

test('a connection changed elsewhere is kept, and removing it again works', async ({ page }) => {
  await openConnections(page);
  const beta = (await env.api.get('/api/connections')).find((c: { name: string }) => c.name === 'Beta');
  await env.api.post(`/api/connections/${beta.id}/update`, { base_rev: beta.rev, name: 'Beta renamed' });

  await remove(page, 'Beta');
  // The refused removal shows what the connection is now.
  await expect(row(page, 'Beta renamed')).toBeVisible();
  await remove(page, 'Beta renamed');
  await expect(row(page, 'Beta')).toHaveCount(0);
});

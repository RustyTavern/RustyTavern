// SPDX-License-Identifier: AGPL-3.0-or-later

// A connection that could not be checked after the address of its server
// changed (#1205).

import { expect, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let before: FakeModel;
let after: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('connection-unchecked', { cards: 1, chats: 1, quickReplies: false });
  before = await startFakeModel({ kind: 'openai', models: ['small', 'large'] });
  after = await startFakeModel({ kind: 'openai', models: ['small'] });
});

test.afterAll(async () => {
  await env?.server.stop();
  await before?.close();
  await after?.close();
  cleanScratch();
});

const row = (page: Page, name: string) => page.locator('.cn li').filter({ has: page.locator('b', { hasText: name }) });
const NOTE = 'Could not be checked after its server changed.';

scenario('a connection whose model is not at the new address says to check it again', async ({ page }) => {
  await Given('two connections to one server', async () => {
    await env.api.addConnection(before.url, { name: 'Small', model: 'small' });
    await env.api.addConnection(before.url, { name: 'Large', model: 'large' });
  });

  await When('its address changes to a server without the model of one', async () => {
    const small = (await env.api.get('/api/connections')).find((c: { name: string }) => c.name === 'Small');
    await env.api.post('/api/endpoints/approve', { url: after.url });
    await env.api.post(`/api/connections/${small.id}/update`, { base_rev: small.rev, url: after.url });
    await page.goto(env.server.url);
    await openSettings(page, 'Connections');
  });

  await Then('that one says so', () => expect(row(page, 'Large')).toContainText(NOTE));
  await And('the other one does not', async () => {
    await expect(row(page, 'Small')).toBeVisible();
    await expect(row(page, 'Small')).not.toContainText(NOTE);
  });
});

scenario('the note goes once a check works', async ({ page }) => {
  await Given('a connection that could not be checked, and its model is there now', async () => {
    after.setModels(['small', 'large']);
    await page.goto(env.server.url);
    await openSettings(page, 'Connections');
    await expect(row(page, 'Large')).toContainText(NOTE);
  });

  await When('it is checked again', async () => {
    await row(page, 'Large').getByRole('button', { name: 'Check again' }).click();
  });
  await Then('the note goes away', () => expect(row(page, 'Large')).not.toContainText(NOTE));
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// Picking the model of a KoboldCpp in admin mode, which a reply then loads
// (#1197).

import { expect, type Locator, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

const files = [
  { file: 'small.kcpps', model: 'Small-7B', context: 4096 },
  { file: 'big.gguf', model: 'big', context: 16384 },
];

let env: Env;
let open: FakeModel;
let locked: FakeModel;
let plain: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('switch-models', { cards: 1, chats: 1, quickReplies: false });
  open = await startFakeModel({ reply: 'The big model answers.', admin: { files, loadMs: 2500 } });
  locked = await startFakeModel({ admin: { files, password: 'e2e-admin' } });
  plain = await startFakeModel();
  for (const m of [open, locked, plain]) await env.api.post('/api/endpoints/approve', { url: m.url });
});

test.afterAll(async () => {
  await env?.server.stop();
  for (const m of [open, locked, plain]) await m?.close();
  cleanScratch();
});

async function check(page: Page, model: FakeModel): Promise<Locator> {
  await page.goto(env.server.url);
  await openSettings(page, 'Connections');
  await page.getByRole('textbox', { name: 'Server address' }).fill(model.url);
  await page.getByRole('button', { name: 'Check', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Server found' });
  await expect(dialog).toBeVisible();
  return dialog;
}

scenario('a reply loads the model picked for its connection', async ({ page }) => {
  await Given('a connection that picked a model which is not loaded', async () => {
    const dialog = await check(page, open);
    await choose(dialog.getByRole('combobox', { name: 'Model' }), 'big.gguf');
    await dialog.getByRole('button', { name: 'Add connection' }).click();
    await expect(page.getByRole('combobox', { name: /^Model for/ })).toContainText('big.gguf');
  });

  await When('a message is sent', async () => {
    await page.goto(env.server.url);
    await page.locator('.list button.row').first().click();
    const box = page.getByRole('textbox', { name: 'Message' });
    await box.fill('Who is there?');
    await box.press('Enter');
  });

  await Then('the chat says that the model loads', () => expect(page.getByText('Loading model big.gguf')).toBeVisible());
  await And('that model writes the reply', async () => {
    await expect(page.getByText('The big model answers.', { exact: true })).toBeVisible();
    await expect(page.getByText('Loading model')).toHaveCount(0);
    expect(open.loads).toEqual(['big.gguf']);
    expect(open.requests.at(-1).max_context_length).toBe(16384);
  });
});

scenario('a list behind a password opens with it', async ({ page }) => {
  const dialog = await Given('a KoboldCpp whose admin calls need a password', () => check(page, locked));
  await And('no models to pick yet', () => expect(dialog.getByRole('combobox', { name: 'Model' })).toHaveCount(0));

  await When('the password is entered', async () => {
    await dialog.getByLabel('Admin password').fill('e2e-admin');
    await dialog.getByRole('button', { name: 'Show models' }).click();
  });

  await Then('its models can be picked', async () => {
    await choose(dialog.getByRole('combobox', { name: 'Model' }), 'The model KoboldCpp started with');
    await dialog.getByLabel('Name (optional)').fill('Behind a password');
    await dialog.getByRole('button', { name: 'Add connection' }).click();
    await expect(page.getByRole('combobox', { name: 'Model for Behind a password' })).toContainText('The model KoboldCpp started with');
  });
  await And('the password stays on the server', async () => {
    expect(JSON.stringify(await env.api.get('/api/connections'))).not.toContain('e2e-admin');
  });
});

scenario('without admin mode the page says how to get a list of models', async ({ page }) => {
  await Given('a KoboldCpp without admin mode', () => env.api.addConnection(plain.url, { name: 'Plain' }));

  await When('the connections are opened', async () => {
    await page.goto(env.server.url);
    await openSettings(page, 'Connections');
  });

  const row = page.locator('.cn .server').filter({ has: page.locator('b', { hasText: 'Plain' }) });
  await Then('there is no model to pick', async () => {
    await expect(row).toBeVisible();
    await expect(page.getByRole('combobox', { name: 'Model for Plain' })).toHaveCount(0);
  });
  await And('the flags for it are named', () => expect(row).toContainText('--admin --admindir'));
});

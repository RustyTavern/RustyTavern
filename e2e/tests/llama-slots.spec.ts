// SPDX-License-Identifier: AGPL-3.0-or-later

// The context size of a llama.cpp server that was started with one model and
// several slots (#1222).

import { expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

let env: Env;
let llama: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('llama-slots', { cards: 1, chats: 1, quickReplies: false });
  llama = await startFakeModel({ kind: 'llamacpp', single: { id: 'Slots-7B', context: 8192, slots: 2 } });
  await env.api.post('/api/endpoints/approve', { url: llama.url });
});

test.afterAll(async () => {
  await env?.server.stop();
  await llama?.close();
  cleanScratch();
});

scenario('a llama.cpp server with several slots shows the context that one slot has', async ({ page }) => {
  const dialog = page.getByRole('dialog', { name: 'Server found' });
  await Given('a llama.cpp server with one model and two slots of 8192 tokens', async () => {
    await page.goto(env.server.url);
    await openSettings(page, 'Connections');
    await page.getByRole('textbox', { name: 'Server address' }).fill(llama.url);
  });

  await When('its address is checked', async () => {
    await page.getByRole('button', { name: 'Check', exact: true }).click();
    await expect(dialog).toContainText('Slots-7B');
  });

  await Then('the size found is the one of a slot', () => expect(dialog).toContainText(/\b8,?192 tokens/));
  await And('the connection keeps that size', async () => {
    await dialog.getByRole('button', { name: 'Add connection' }).click();
    await expect(page.getByText(/8,192 tokens of context/).first()).toBeVisible();
  });
});

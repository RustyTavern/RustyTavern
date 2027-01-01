// SPDX-License-Identifier: AGPL-3.0-or-later

// The chat's "Profile and preset" dialog offers every preset that gives a
// reply its values, text completion presets included (#1219).

import { expect } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { And, Given, scenario as test, Then, When } from '../lib/scenario.ts';
import { choose } from '../lib/select.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;
let presetId: number;

test.beforeAll(async () => {
  env = await seededServer('conn-presets', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Fine.', delayMs: 5 });
  await env.api.addConnection(model.url, { name: 'Alpha' });
  const res = await env.api.raw(
    'POST',
    '/api/presets/import?op_id=op-tc-preset&name=Warm&kind=text_completion',
    { temp: 0.7, rep_pen: 1.1, top_k: 40 },
  );
  presetId = (await res.json()).id;
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

test('a text completion preset in use is named in the dialog and can be picked', async ({ page }) => {
  const dialog = page.getByRole('dialog', { name: 'Profile and preset' });
  await Given('an imported text completion preset', async () => {
    expect(presetId).toBeGreaterThan(0);
  });
  await When('I open a chat and its profile and preset dialog', async () => {
    await page.goto(env.server.url);
    await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
    await page.getByTestId('chat-connection').click();
    await expect(dialog).toBeVisible();
  });
  await Then('I can pick the preset by name for my default', async () => {
    await choose(dialog.getByRole('combobox', { name: 'Preset for Default' }), 'Warm');
    await expect(dialog.getByTestId('chat-connection-now')).toContainText('Preset: Warm');
  });
  await And('the dropdown shows its name, not "Deleted connection"', async () => {
    const box = dialog.getByRole('combobox', { name: 'Preset for Default' });
    await expect(box).toContainText('Warm');
    await expect(dialog).not.toContainText('Deleted connection');
  });
});

test('a preset that was deleted reads "Deleted preset"', async ({ page }) => {
  const dialog = page.getByRole('dialog', { name: 'Profile and preset' });
  await Given('my default preset is then deleted', async () => {
    const { rev } = await env.api.get(`/api/presets/${presetId}`);
    await env.api.post('/api/trash/delete', { kind: 'preset', id: presetId, base_rev: rev });
  });
  await When('I open the dialog', async () => {
    await page.goto(env.server.url);
    await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
    await page.getByTestId('chat-connection').click();
  });
  await Then('the preset dropdown reads "Deleted preset"', async () => {
    await expect(dialog.getByRole('combobox', { name: 'Preset for Default' })).toContainText('Deleted preset');
    await expect(dialog).not.toContainText('Deleted connection');
  });
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// Long connection and preset names stay inside the window (#1218).

import { type Page, expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';

const LONG = 'DavidAU-Qwen3.5-27B-HERETIC-PACKARD-Heretic-Uncensored-Turbo-Brilliance-V2.0-50X.i1-IQ4_XS';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('long-names', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'Yes.' });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  await env.api.post('/api/connections', { url: model.url, name: LONG });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function openDialog(page: Page) {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  await page.getByTestId('chat-connection').click();
  const dialog = page.getByRole('dialog', { name: 'Connection and preset' });
  await expect(dialog.getByRole('combobox', { name: 'Connection for Default' })).toBeVisible();
  return dialog;
}

scenario('a long connection name does not widen the chat connection dialog', { tag: '@phone' }, async ({ page }) => {
  await Given('a connection with a very long name', () => env.api.get('/api/connections'));
  const dialog = await When('the dialog opens and the name is picked as the default', async () => {
    const d = await openDialog(page);
    await d.getByRole('combobox', { name: 'Connection for Default' }).click();
    await page.getByRole('option', { name: LONG }).getByRole('button').click();
    await expect(d.getByRole('combobox', { name: 'Connection for Default' })).toHaveText(LONG);
    return d;
  });
  await Then('the dialog does not scroll sideways', async () => {
    const sizes = await dialog.locator('.dialog').evaluate((el) => ({ inside: el.scrollWidth, own: el.clientWidth }));
    expect(sizes.inside).toBeLessThanOrEqual(sizes.own);
  });
});

scenario('the open list stays in the window and shows the whole name', { tag: '@phone' }, async ({ page }) => {
  const dialog = await Given('the chat connection dialog', () => openDialog(page));
  const list = await When('a connection list is opened', async () => {
    await dialog.getByRole('combobox', { name: 'Connection for This chat' }).click();
    return page.getByRole('listbox', { name: 'Connection for This chat' });
  });
  await Then('the list is inside the window and the long name is not cut off', async () => {
    const box = (await list.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    const name = await list.getByRole('button', { name: LONG }).evaluate((el) => ({ inside: el.scrollWidth, own: el.clientWidth }));
    expect(name.inside).toBeLessThanOrEqual(name.own);
  });
});

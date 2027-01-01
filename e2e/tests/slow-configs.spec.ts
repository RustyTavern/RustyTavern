// SPDX-License-Identifier: AGPL-3.0-or-later

// KoboldCpp configs that take long to load, or that cannot be told from a
// failed load (#1212, #1254).

import { expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch, startServer } from '../lib/server.ts';

const files = [
  { file: 'small.kcpps', model: 'Small-7B', context: 4096 },
  { file: 'other.kcpps', model: 'Other-13B', context: 8192 },
];

let env: Env;
let model: FakeModel;

test.afterEach(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

/** A chat on a KoboldCpp whose connection picked `other.kcpps`. */
async function picked(label: string, admin: { loadMs: number; noStart?: boolean }) {
  env = await seededServer(label, { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'The other model answers.', admin: { files, ...admin } });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  await env.api.addConnection(model.url, { name: 'Kobold', model: 'other.kcpps' });
}

async function send(page: import('@playwright/test').Page) {
  await page.goto(env.server.url);
  await page.locator('.list button.row').first().click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('Who is there?');
  await box.press('Enter');
}

scenario('a config that came up while nobody waited is not loaded again', async ({ page }) => {
  await Given('a reply that waits for a config', async () => {
    await picked('slow-config', { loadMs: 2500 });
    await send(page);
    await expect.poll(() => model.loads, { timeout: 15_000 }).toEqual(['initial_model', 'other.kcpps']);
  });

  await When('RustyTavern stops, the config comes up and RustyTavern runs again', async () => {
    await env.server.stop('SIGKILL');
    await page.waitForTimeout(3000);
    env.server = await startServer({ dataDir: env.dataDir, port: env.server.port });
  });

  await Then('the config writes the reply', () =>
    expect(page.getByText('The other model answers.', { exact: true })).toBeVisible({ timeout: 20_000 }));
  await And('KoboldCpp was not asked for it again', () => expect(model.loads).toEqual(['initial_model', 'other.kcpps']));
});

scenario('a KoboldCpp without its start model in the list says what to do', async ({ page }) => {
  await Given('a picked config on a KoboldCpp that does not list its start model', () =>
    picked('no-start-model', { loadMs: 300, noStart: true }));

  await When('a message is sent', () => send(page));

  await Then('the chat says what is missing and what to pick', async () => {
    await expect(page.getByText(/does not list the model it was started with/).first()).toBeVisible();
    await expect(page.getByText(/pick a \.gguf file/).first()).toBeVisible();
  });
  await And('nothing was loaded', () => expect(model.loads).toEqual([]));
});

scenario('an edited config that fails to load is not answered by the start model', async ({ page }) => {
  const small = { model: 'Small-7B', context: 4096 };
  await Given('a config that loaded a small model', async () => {
    await picked('edited-config', { loadMs: 300 });
    model.restart([{ file: 'tiny.kcpps', model: 'Tiny-1B', context: 2048 }, { file: 'other.kcpps', ...small }]);
    await send(page);
    await expect(page.getByText('The other model answers.', { exact: true })).toBeVisible({ timeout: 20_000 });
  });
  await And('KoboldCpp was started with that model and has a third one loaded, and the config names another one now', () => {
    const tiny = { file: 'tiny.kcpps', model: 'Tiny-1B', context: 2048 };
    model.restart([{ file: 'small.kcpps', ...small }, files[1], tiny], 'tiny.kcpps');
    model.loads.length = 0;
  });

  await When('a message is sent, and the load after the start model fails', async () => {
    model.failLoad(3);
    await send(page);
  });

  await Then('the chat says that the file did not load', () =>
    expect(page.getByText(/KoboldCpp came back with "Small-7B", so nothing was written/).first()).toBeVisible({
      timeout: 20_000,
    }));
  await And('the start model wrote nothing', () => {
    expect(model.loads).toEqual(['other.kcpps', 'initial_model', 'other.kcpps']);
    expect(model.requests).toHaveLength(1);
  });
});

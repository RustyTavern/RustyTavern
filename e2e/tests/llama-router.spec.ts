// SPDX-License-Identifier: AGPL-3.0-or-later

// Picking a model of a llama.cpp server that was started without one, which
// llama.cpp then loads for a reply (#1198).

import { expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

let env: Env;
let llama: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('llama-router', { cards: 1, chats: 1, quickReplies: false });
  llama = await startFakeModel({
    kind: 'llamacpp',
    reply: 'The picked model answers.',
    router: {
      models: [
        { id: 'org/small-GGUF:Q4_K_M', context: 4096 },
        { id: 'big', context: 16384 },
        { id: 'too-large', context: 32768, broken: true },
      ],
      loadMs: 2500,
      most: 1,
    },
  });
  await env.api.post('/api/endpoints/approve', { url: llama.url });
});

test.afterAll(async () => {
  await env?.server.stop();
  await llama?.close();
  cleanScratch();
});

async function send(page: import('@playwright/test').Page, text: string) {
  await page.goto(env.server.url);
  await page.locator('.list button.row').first().click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill(text);
  await box.press('Enter');
}

scenario('a reply waits while llama.cpp loads the model picked for its connection', async ({ page }) => {
  const dialog = page.getByRole('dialog', { name: 'Server found' });
  await Given('a llama.cpp server with several models', async () => {
    await page.goto(env.server.url);
    await openSettings(page, 'Connections');
    await page.getByRole('textbox', { name: 'Server address' }).fill(llama.url);
    await page.getByRole('button', { name: 'Check', exact: true }).click();
    await expect(dialog).toContainText('llama.cpp');
  });
  await And('a connection that picked one of them, which loads nothing yet', async () => {
    await choose(dialog.getByRole('combobox', { name: 'Model' }), 'big');
    await dialog.getByLabel('Name (optional)').fill('Router');
    await dialog.getByRole('button', { name: 'Add connection' }).click();
    await expect(page.getByRole('combobox', { name: 'Model for Router' })).toContainText('big');
    expect(llama.loads).toEqual([]);
  });

  await When('a message is sent', () => send(page, 'Who is there?'));

  await Then('the chat says that the model loads', () => expect(page.getByText('Loading model big')).toBeVisible());
  await And('that model writes the reply', async () => {
    await expect(page.getByText('The picked model answers.', { exact: true })).toBeVisible();
    await expect(page.getByText('Loading model')).toHaveCount(0);
    expect(llama.loads).toEqual(['big']);
    expect(llama.requests.at(-1).model).toBe('big');
  });
});

scenario('the chat says that the model loads when the answer to the request comes late', async ({ page }) => {
  await Given('a connection that switched to a model that is not loaded', async () => {
    await page.goto(env.server.url);
    await openSettings(page, 'Connections');
    const model = page.getByRole('combobox', { name: 'Model for Router' });
    await choose(model, 'org/small-GGUF:Q4_K_M');
    await expect(model).toContainText('small-GGUF');
  });
  await And('a connection on which the answer arrives after the news that the model loads', () =>
    page.route('**/api/chats/*/generate', async (route) => {
      const answer = await route.fetch();
      await new Promise((done) => setTimeout(done, 700));
      await route.fulfill({ response: answer });
    }),
  );

  const answered = page.waitForResponse('**/api/chats/*/generate');
  await When('a message is sent', async () => {
    await send(page, 'Who is there now?');
    await answered;
  });

  await Then('the chat still says that the model loads', () => expect(page.getByText(/Loading model .*small-GGUF/)).toBeVisible({ timeout: 1000 }));
  await And('that model writes the reply', async () => {
    await expect(page.getByText('The picked model answers.', { exact: true })).toHaveCount(2);
    expect(llama.requests.at(-1).model).toBe('org/small-GGUF:Q4_K_M');
  });
});

scenario('a model that does not load ends the reply with an error that names it', async ({ page }) => {
  await Given('a connection that switched to a model which is too large', async () => {
    await page.goto(env.server.url);
    await openSettings(page, 'Connections');
    const model = page.getByRole('combobox', { name: 'Model for Router' });
    await choose(model, 'too-large');
    await expect(model).toContainText('too-large');
  });

  await When('a message is sent', () => send(page, 'Are you still there?'));

  await Then('the error names the model and says what to do', () => expect(page.getByText(/Could not load "too-large".*memory/).first()).toBeVisible());
});

const warning = (page: import('@playwright/test').Page) => page.getByText('llama.cpp keeps 1 model loaded at a time, and these profiles use 2. Replies can wait while it switches.');

scenario('profiles that use more models than llama.cpp holds get a warning', async ({ page }) => {
  await Given('a llama.cpp that holds one model, and one profile', async () => {
    await page.goto(env.server.url);
    await openSettings(page, 'Connections');
    await expect(page.getByRole('combobox', { name: 'Model for Router' })).toBeVisible();
    await expect(warning(page)).toHaveCount(0);
  });

  await When('a second profile picks another model', async () => {
    const first = (await env.api.get('/api/connections')).find((c: { name: string }) => c.name === 'Router');
    const second = await env.api.post(`/api/connections/${first.id}/duplicate`, { op_id: 'op-e2e-router-dup', name: 'Second', settings: false });
    await env.api.post(`/api/connections/${second.id}/update`, { op_id: 'op-e2e-router-pick', base_rev: second.rev, model: 'big' });
    await page.reload();
    await openSettings(page, 'Connections');
  });
  await Then('the page says that replies can wait', () => expect(warning(page)).toBeVisible());
});

scenario('profiles that use one model again get no warning', async ({ page }) => {
  await Given('two profiles with a model each', async () => {
    await page.goto(env.server.url);
    await openSettings(page, 'Connections');
    await expect(warning(page)).toBeVisible();
  });
  await When('both use the same model', () => choose(page.getByRole('combobox', { name: 'Model for Router' }), 'big'));
  await Then('the warning goes away', () => expect(warning(page)).toHaveCount(0));
});

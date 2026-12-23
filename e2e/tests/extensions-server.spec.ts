// SPDX-License-Identifier: AGPL-3.0-or-later

// Extensions with a part in the server (EXT-02): the sample from install to
// the prompt the model gets, and one that hangs. What a hostile one can
// reach is tested in crates/rt-ext/tests/wasm.rs.

import { expect, test, type Page } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { clockDir, enable, find, install, serverGuest, uninstall } from '../lib/extensions.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, until } from '../lib/server.ts';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('ext-server', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'The door opens.' });
  await env.api.addConnection(model.url);
});

test.afterEach(async () => {
  for (const e of await env.api.get<any[]>('/api/extensions')) await uninstall(env.api, e.id);
});

test.afterAll(async () => {
  await model?.close();
  await env?.server.stop();
  cleanScratch();
});

async function openSettings(page: Page) {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await page.getByRole('button', { name: 'Extensions…', exact: true }).click();
}

const chatId = async () => (await env.api.get<any[]>('/api/chats'))[0].id as number;

async function openChat(page: Page) {
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${await chatId()}`);
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

/** Sends a message and waits for the reply; the prompt the model got. */
async function say(page: Page, text: string): Promise<string> {
  const before = model.requests.length;
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill(text);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await until('a request to the model', async () => model.requests.length > before);
  await until('the reply to end', async () => (await env.api.get<any[]>('/api/generations')).every((g) => g.finished_at !== null));
  return model.requests.at(-1).prompt;
}

test('the story clock: installed, in the prompt, moved on by a reply and set in its panel', { tag: '@phone' }, async ({ page }) => {
  await openSettings(page);
  await page.getByTestId('extension-folder').setInputFiles(clockDir);
  const consent = page.getByRole('dialog', { name: 'Turn on Story clock?' });
  await expect(consent).toContainText('Run on the server, also when the app is closed');
  await expect(consent).toContainText('Add text to what the model is sent for each reply');
  await expect(consent).toContainText('Read your chats');
  await consent.getByRole('button', { name: 'Turn on' }).click();
  const card = page.getByRole('article', { name: 'Story clock' });
  await expect(card.getByText('Runs on the server, also when the app is closed')).toBeVisible();

  await openChat(page);
  expect(await say(page, 'Hello?')).toContain('It is 08:00 in the story.');
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Story clock' }).click();
  const time = page.getByTestId('extension-panel').getByRole('textbox', { name: 'Time in the story' });
  await expect(time).toHaveValue('08:10');
  // A refresh that is still on its way must not draw over the error.
  const read = '**/api/ext/story-clock/server/time';
  await page.route(read, async (r) => {
    await new Promise((done) => setTimeout(done, 1500));
    await r.continue();
  });
  const [refresh] = await Promise.all([
    page.waitForRequest(read),
    env.api.post('/api/ext/story-clock/state', { key: 'unrelated', value: 1, base_rev: 0 }),
  ]);
  await time.fill('nonsense');
  await time.press('Enter');
  await (await refresh.response())?.finished();
  await page.unroute(read);
  await expect(page.getByTestId('extension-panel')).toContainText('Enter a time such as 21:30.');
  await page.getByTestId('extension-panel').getByRole('button', { name: 'Try again' }).click();
  await time.fill('21:30');
  await time.press('Enter');
  // The box shows what was typed before the server has it.
  await until('the time to be saved', async () => (await env.api.get<any>('/api/ext/story-clock/state'))[`chat.${await chatId()}`]?.value === 21 * 60 + 30);
  await expect(time).toHaveValue('21:30');

  await openChat(page);
  expect(await say(page, 'And now?')).toContain('It is 21:30 in the story.');
});

test('one that hangs does not keep a reply, is paused, and can be started again', async ({ page }) => {
  await install(env.api, serverGuest('stuck', { name: 'Stuck', permissions: ['storage', 'hook:before-prompt'] }));
  await enable(env.api, 'stuck');
  await env.api.post('/api/ext/stuck/state', { key: 'before-prompt', value: { do: 'loop' }, base_rev: 0 });
  await openChat(page);
  for (let i = 1; i <= 3; i++) {
    await say(page, `Hello ${i}`);
    await until('the failure to be kept', async () => (await find(env.api, 'stuck')).problem !== null);
  }
  await expect(page.getByText('The door opens.').last()).toBeVisible();
  await until('it to be paused', async () => (await find(env.api, 'stuck')).paused);

  await openSettings(page);
  const card = page.getByRole('article', { name: 'Stuck' });
  await expect(card).toContainText('Paused, because it kept failing on the server. Before a prompt: it was stopped after 3 seconds.');
  // Paused means it is not called any more, so nothing new goes wrong.
  const { problem } = await find(env.api, 'stuck');
  await openChat(page);
  await say(page, 'Quick');
  expect((await find(env.api, 'stuck')).problem).toEqual(problem);

  await openSettings(page);
  await card.getByRole('button', { name: 'Start again' }).click();
  await expect(card.getByText('Runs on the server, also when the app is closed')).toBeVisible();
  expect((await find(env.api, 'stuck')).paused).toBe(false);
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// UI extensions (EXT-01): the sample extension from install to uninstall,
// what a user has to agree to, and full access ones.

import { expect, test, type Page } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { enable, extension, files, find, install, sample, sampleDir, trust, uninstall } from '../lib/extensions.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, until } from '../lib/server.ts';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('extensions', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'Dragons, lanterns, doors' });
  await env.api.addConnection(model.url);
});

test.afterEach(async () => {
  for (const e of await env.api.get<any[]>('/api/extensions')) await uninstall(env.api, e.id);
  model.setDelay(0);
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
  await expect(page.getByRole('heading', { name: 'Extensions', level: 1 })).toBeVisible();
}

const chatId = async () => (await env.api.get<any[]>('/api/chats'))[0].id as number;

async function openChat(page: Page) {
  // Another address first: a change of only the part after # loads nothing.
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${await chatId()}`);
  await expect(box(page)).toBeVisible();
}

const box = (page: Page) => page.getByRole('textbox', { name: 'Message' });
const panel = (page: Page) => page.getByTestId('extension-panel');
const card = (page: Page, name: string) => page.getByRole('article', { name });

async function openPanel(page: Page, title: string) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: title }).click();
}

test('the sample is installed, agreed to and used', { tag: '@phone' }, async ({ page }) => {
  await openSettings(page);
  await page.getByTestId('extension-folder').setInputFiles(sampleDir);
  const consent = page.getByRole('dialog', { name: 'Turn on Word count?' });
  await expect(consent).toContainText('Read the chat you have open');
  await expect(consent).toContainText('Ask your model for text');
  // Installed, but nothing runs before the user agrees.
  expect((await find(env.api, 'word-count')).allowed).toBe(false);
  await consent.getByRole('button', { name: 'Turn on' }).click();
  await expect(card(page, 'Word count').getByText('Running')).toBeVisible();

  await openChat(page);
  await openPanel(page, 'Word count');
  await expect(panel(page)).toContainText('From the extension Word count');
  await expect(panel(page).getByRole('listitem').filter({ hasText: 'Messages' })).toContainText('5');
  const mine = panel(page).getByRole('checkbox', { name: 'Count only my messages' });
  await mine.click();
  await expect(mine).toBeChecked();
  await expect(panel(page).getByRole('listitem').filter({ hasText: 'Messages' })).toContainText('2');

  // The setting is on the server, so a new page starts with it.
  await openChat(page);
  await box(page).fill('/wordc');
  await expect(page.getByRole('option')).toContainText('Count the words in this chat');
  await box(page).fill('/wordcount');
  await page.getByRole('button', { name: 'Run', exact: true }).click();
  await expect(page.getByText(/Word count: \d+ words in 2 messages/)).toBeVisible();
  await expect(box(page)).toHaveValue('');
});

test('a message action and /help', async ({ page }) => {
  await install(env.api, sample());
  await enable(env.api, 'word-count');
  await openChat(page);
  await page.getByRole('button', { name: 'Message actions' }).last().click();
  await page.getByRole('button', { name: 'Count words' }).click();
  await expect(page.getByText(/Word count: \d+ words/)).toBeVisible();
  await box(page).fill('/help');
  await box(page).press('Enter');
  await expect(page.getByRole('dialog', { name: /command/i })).toContainText('/wordcount');
});

test('a model request survives a closed tab and stays behind the queue', async ({ page, context }) => {
  model.setDelay(400);
  await install(env.api, sample());
  await enable(env.api, 'word-count');
  await openChat(page);
  await openPanel(page, 'Word count');
  await panel(page).getByRole('button', { name: 'Ask the model for topics' }).click();
  await expect(panel(page)).toContainText('Writing…');
  const [job] = await env.api.get<any[]>('/api/generations');
  expect(job).toMatchObject({ owner: 'ext:word-count', label: 'Word count: Topics', kind: 'text' });
  await page.close();

  await until('the job to finish with no tab open', async () => (await env.api.get<any>(`/api/generations/${job.id}`)).status === 'done');
  const next = await context.newPage();
  await openChat(next);
  await openPanel(next, 'Word count');
  await expect(panel(next)).toContainText('Dragons, lanterns, doors');
  await panel(next).getByRole('button', { name: 'Clear' }).click();
  await expect(panel(next).getByRole('button', { name: 'Ask the model for topics' })).toBeVisible();
  expect(await env.api.get('/api/ext/word-count/generations')).toEqual([]);
});

test('turning it off on another device takes it away here at once', async ({ page }) => {
  await install(env.api, sample());
  await enable(env.api, 'word-count');
  await openChat(page);
  await openPanel(page, 'Word count');
  await expect(panel(page)).toContainText('Messages');
  await enable(env.api, 'word-count', false);
  await expect(panel(page)).toContainText('This panel comes from an extension that is not running.');
  await expect(page.locator('iframe')).toHaveCount(0);
  await box(page).fill('/wordcount');
  await expect(page.getByText('No command starts with /wordcount')).toBeVisible();
});

test('an update that needs more waits until the user agrees again', { tag: '@phone' }, async ({ page }) => {
  const first = extension('notes', "export default (rt) => rt.ui.panel({ id: 'p', title: 'Notes' }).render([{ type: 'text', text: 'v1' }]);", { name: 'Notes', permissions: ['ui:panel'] });
  await install(env.api, first);
  await enable(env.api, 'notes');
  await openSettings(page);
  await expect(card(page, 'Notes').getByText('Running')).toBeVisible();

  const next = extension('notes', first.code.replace('v1', 'v2'), { name: 'Notes', version: '1.1.0', permissions: ['ui:panel', 'chat:read'] });
  await page.getByTestId('extension-files').setInputFiles(files(next));
  await page.getByRole('alertdialog').getByRole('button', { name: 'Update' }).click();
  const consent = page.getByRole('dialog', { name: 'Turn on Notes?' });
  await consent.getByRole('button', { name: 'Cancel' }).click();
  await expect(card(page, 'Notes')).toContainText('Off until you agree to what this version needs.');
  await expect(card(page, 'Notes').getByRole('button', { name: 'Notes', exact: true })).toHaveCount(0);

  await card(page, 'Notes').getByRole('button', { name: 'Review…' }).click();
  await consent.getByRole('button', { name: 'Turn on' }).click();
  await card(page, 'Notes').getByRole('button', { name: 'Notes', exact: true }).click();
  await expect(panel(page)).toContainText('v2');
});

test('uninstalling moves its data to the trash', async ({ page }) => {
  await install(env.api, sample());
  await enable(env.api, 'word-count');
  await env.api.post('/api/ext/word-count/state', { key: 'mine-only', value: true, base_rev: 0 });
  await openSettings(page);
  await card(page, 'Word count').getByRole('button', { name: 'Uninstall Word count' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Uninstall' }).click();
  await expect(page.getByText('No extensions yet.')).toBeVisible();
  await expect(page.locator('iframe')).toHaveCount(0);
  const trash = await env.api.get<any[]>('/api/trash');
  expect(trash.find((x) => x.kind === 'extension_data')).toMatchObject({ name: 'word-count' });
});

test('a broken one says why and can be started again', async ({ page }) => {
  await install(env.api, extension('broken', "export default () => { throw new Error('no luck'); };", { name: 'Broken' }));
  await enable(env.api, 'broken');
  await openSettings(page);
  await expect(card(page, 'Broken')).toContainText('Stopped: no luck');
  await card(page, 'Broken').getByRole('button', { name: 'Start again' }).click();
  await expect(card(page, 'Broken')).toContainText('Stopped: no luck');
  // A bad package says what is wrong with it.
  await page.getByTestId('extension-files').setInputFiles(files(extension('Bad Name', 'x')));
  await expect(page.getByRole('alert')).toContainText('lowercase letters');
});

test('full access needs an admin, then the user', async ({ page }) => {
  // Only code in the page itself can do this.
  const code = "export default () => { document.body.dataset.extension = 'was here'; };";
  await openSettings(page);
  await page.getByTestId('extension-files').setInputFiles(files(extension('deep', code, { name: 'Deep', kind: 'trusted' })));
  const row = card(page, 'Deep');
  await expect(row).toContainText('Off until an admin allows it on this server.');
  await expect(row.getByRole('checkbox', { name: 'Turn on Deep' })).toBeDisabled();
  await row.getByRole('checkbox', { name: 'Allow Deep on this server' }).click();
  await expect(page.getByRole('alertdialog')).toContainText('It has full access');
  await page.getByRole('alertdialog').getByRole('button', { name: 'Allow' }).click();
  expect(await page.locator('body').getAttribute('data-extension')).toBeNull();

  await row.getByRole('checkbox', { name: 'Turn on Deep' }).click();
  await page.getByRole('dialog', { name: 'Turn on Deep?' }).getByRole('button', { name: 'Turn on' }).click();
  await expect(page.locator('body')).toHaveAttribute('data-extension', 'was here');
  await row.getByRole('checkbox', { name: 'Turn on Deep' }).click();
  await expect(row).toContainText('Reload the page to finish turning it off');
});

test('the address can keep extensions out of a tab', async ({ page }) => {
  await install(env.api, extension('deep', "export default () => { document.body.textContent = ''; };", { name: 'Deep', kind: 'trusted' }));
  await trust(env.api, 'deep');
  await enable(env.api, 'deep');
  await page.goto(`${env.server.url}/?extensions=off`);
  await page.getByRole('button', { name: 'Settings', exact: true }).first().click();
  await page.getByRole('button', { name: 'Extensions…', exact: true }).click();
  await expect(page.getByText('Extensions are off in this tab')).toBeVisible();
  await card(page, 'Deep').getByRole('checkbox', { name: 'Turn on Deep' }).click();
  await until('it to be off', async () => !(await find(env.api, 'deep')).enabled);
});

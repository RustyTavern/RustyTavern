// SPDX-License-Identifier: AGPL-3.0-or-later

// Copying characters and chats from one server to another (OPS-14), by link
// and as a file. Both servers run here; a real phone stays a manual check.

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { Api } from '../lib/api.ts';
import { cleanScratch, scratch, type Server, startServer } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let from: Env;
let to: Server;
let there: Api;

test.beforeAll(async () => {
  from = await seededServer('copy-from', { cards: 3, chats: 1 });
  to = await startServer({ dataDir: scratch('copy-to') });
  there = new Api(to.url);
});

test.afterAll(async () => {
  await from?.server.stop();
  await to?.stop();
  cleanScratch();
});

async function openCopy(page: Page, url: string) {
  await page.goto(url);
  await page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await page.getByRole('button', { name: 'Copy characters and chats…' }).click();
  await expect(page.getByRole('heading', { name: 'Copy to another server', level: 1 })).toBeVisible();
}

const chatsOf = async (api: Api) => (await api.call('GET', '/api/chats/index')).chats as { id: number; title: string; message_count: number }[];
const charactersOf = async (api: Api) => (await api.call('GET', '/api/characters')).characters as { id: number; name: string }[];

test('a link copies a character with its chats, after a look and an approval', async ({ browser }) => {
  const sender = await (await browser.newContext()).newPage();
  await openCopy(sender, from.server.url);
  await expect(sender.getByText('Pick characters or chats to copy.')).toBeVisible();
  await expect(sender.getByRole('button', { name: 'Make a copy link' })).toBeDisabled();

  const chat = (await chatsOf(from.api))[0]!;
  await sender.getByRole('searchbox', { name: 'Search chats' }).filter({ visible: true }).last().fill(chat.title);
  await sender.getByRole('group', { name: 'Chats' }).getByRole('checkbox').first().check();
  await expect(sender.getByText(/^About .+: 1 character, 1 chat, \d+ messages?/)).toBeVisible();
  await sender.getByRole('button', { name: 'Make a copy link' }).click();
  // Listening on localhost only: said, with the way to change it.
  await expect(sender.getByText(/listening on this computer only/)).toBeVisible();
  const link = (await sender.locator('code.link').textContent())!.trim();
  expect(link).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/#\/copy\/\w{4}-\w{4}-\w{4}$/);

  const receiver = await (await browser.newContext()).newPage();
  await openCopy(receiver, to.url);
  await receiver.getByLabel('Copy link from the other server').fill(link);
  await receiver.getByRole('button', { name: 'Look' }).click();
  await receiver.getByRole('button', { name: `Allow RustyTavern to connect to ${from.server.url}` }).click();
  await expect(receiver.getByText(/offers about .+: 1 character, 1 chat/)).toBeVisible();
  expect(await chatsOf(there)).toHaveLength(0);
  await receiver.getByRole('button', { name: 'Copy here' }).click();
  await expect(receiver.getByText(/Copy finished\. Added: 1 character, 1 chat/)).toBeVisible();
  const [copied] = await chatsOf(there);
  expect(copied).toMatchObject({ title: chat.title, message_count: chat.message_count });
  // The chat list caught up by itself.
  await expect(receiver.getByText(chat.title).filter({ visible: true }).first()).toBeVisible();

  // Again: nothing new.
  await receiver.getByRole('button', { name: 'Look' }).click();
  await receiver.getByRole('button', { name: 'Copy here' }).click();
  await expect(receiver.getByText('Everything in it was already here.')).toBeVisible();
  expect(await chatsOf(there)).toHaveLength(1);

  // Stopped sharing: the link is dead.
  await sender.getByRole('button', { name: 'Stop sharing' }).click();
  await expect(sender.locator('code.link')).toHaveCount(0);
  await receiver.getByRole('button', { name: 'Look' }).click();
  await expect(receiver.getByRole('alert')).toHaveText(/does not work any more/);
});

test('a saved file copies the rest, and a broken one adds nothing', async ({ page, browser }) => {
  await openCopy(page, from.server.url);
  const picker = page.locator('.picker').getByRole('option');
  await expect(picker).toHaveCount((await charactersOf(from.api)).length);
  for (const option of await picker.all()) await option.click();
  await expect(page.getByText(/^About /)).toBeVisible();
  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Save as a file' }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe('rustytavern-copy.zip');

  const receiver = await (await browser.newContext()).newPage();
  await openCopy(receiver, to.url);
  const input = receiver.locator('input[type=file][accept*=zip]');
  await input.setInputFiles({ name: 'notes.zip', mimeType: 'application/zip', buffer: Buffer.from('not a copy') });
  await expect(receiver.getByText(/failed, and nothing was added\. This is not a whole RustyTavern copy/)).toBeVisible();
  expect(await charactersOf(there)).toHaveLength(1);

  await input.setInputFiles(await file.path());
  await expect(receiver.getByText(/Copy finished\. Added:/)).toBeVisible();
  const names = (list: { name: string }[]) => list.map((c) => c.name).sort();
  expect(names(await charactersOf(there))).toEqual(names(await charactersOf(from.api)));
  expect((await chatsOf(there)).length).toBe((await chatsOf(from.api)).length);
});

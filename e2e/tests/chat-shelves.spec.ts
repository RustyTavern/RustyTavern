// SPDX-License-Identifier: AGPL-3.0-or-later

// Chat folders and collections (CHAT-11): make them, put several chats in
// them, group and filter the list, a character's own chats, a second device,
// a stale change, and a list of over 500 chats.

import { type Browser, expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { choose } from '../lib/select.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let hero = 0;

test.beforeAll(async () => {
  env = await seededServer('chat-shelves', { cards: 2, chats: 1, quickReplies: false });
});

test.beforeEach(async () => {
  const now = await index();
  if (now.chats.length) await env.api.post('/api/chats/trash', { chats: now.chats.map((c: any) => ({ id: c.id, base_rev: c.rev })) });
  for (const kind of ['folder', 'collection'])
    for (const s of now[`${kind}s`]) await env.api.post('/api/trash/delete', { kind: `chat_${kind}`, id: s.id, base_rev: s.rev });
  hero = (await env.api.get<any>('/api/characters')).characters[0].id;
  for (const title of ['Alpha', 'Beta', 'Gamma']) await env.api.post('/api/chats', { character_id: hero, title });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const index = () => env.api.get<any>('/api/chats/index');
const chatNamed = async (title: string) => (await index()).chats.find((c: any) => c.title === title);

async function openList(page: Page) {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await expect(row(page, 'Alpha')).toBeVisible();
}

const list = (page: Page) => page.locator('aside .list');
const row = (page: Page, title: string) => list(page).locator('.row').filter({ hasText: title });
const bar = (page: Page) => page.getByRole('toolbar', { name: 'Selected chats' });
const heads = (page: Page) => list(page).locator('.group');

async function pick(page: Page, ...titles: string[]) {
  await page.getByRole('button', { name: 'Select chats' }).click();
  for (const title of titles) await list(page).getByRole('checkbox', { name: `Select ${title}`, exact: true }).check();
  await expect(bar(page)).toContainText(`${titles.length} selected`);
}

async function answer(page: Page, name: string) {
  const dlg = page.getByRole('alertdialog').or(page.getByRole('dialog')).last();
  await dlg.getByRole('textbox').fill(name);
  await dlg.getByRole('textbox').press('Enter');
}

test('picked chats go into a new folder, and deleting the folder keeps them', { tag: '@phone' }, async ({ page }) => {
  await openList(page);
  await pick(page, 'Alpha', 'Gamma');
  await choose(bar(page).getByRole('combobox', { name: 'Move to folder' }), 'New folder…');
  await answer(page, 'Voyage');
  await expect(page.getByText('Moved 2 chats to "Voyage".')).toBeVisible();
  await expect(bar(page)).toHaveCount(0);

  await choose(page.getByRole('combobox', { name: 'Group chats by' }), 'By folder');
  await expect(heads(page)).toHaveText([/Voyage\s*2/, /No folder\s*1/]);
  // A closed group stays closed after a reload.
  await heads(page).first().click();
  await expect(row(page, 'Alpha')).toHaveCount(0);
  await page.reload();
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await expect(row(page, 'Beta')).toBeVisible();
  await expect(row(page, 'Alpha')).toHaveCount(0);

  await page.getByRole('button', { name: 'Folders and collections' }).click();
  const dlg = page.getByRole('dialog', { name: 'Folders and collections' });
  await dlg.getByRole('button', { name: 'Rename Voyage' }).click();
  await answer(page, 'Journey');
  await expect(dlg.getByText('Journey')).toBeVisible();
  await dlg.getByRole('button', { name: 'Delete Journey' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Move to trash' }).click();
  await expect(dlg.getByText('Journey')).toHaveCount(0);
  await dlg.getByRole('button', { name: 'Close' }).click();
  await expect(row(page, 'Alpha')).toBeVisible();
  await expect(heads(page)).toHaveText([/No folder\s*3/]);
});

test('a chat can be in two collections, and the list shows one of them', { tag: '@phone' }, async ({ page }) => {
  await env.api.post('/api/chat-collections', { name: 'Best' });
  await openList(page);
  await pick(page, 'Alpha');
  await choose(bar(page).getByRole('combobox', { name: 'Add to collection' }), 'Best');
  await expect(page.getByText('Added 1 chat to "Best".')).toBeVisible();
  await pick(page, 'Alpha', 'Beta');
  await choose(bar(page).getByRole('combobox', { name: 'Add to collection' }), 'New collection…');
  await answer(page, 'Long');
  await expect(page.getByText('Added 2 chats to "Long".')).toBeVisible();
  expect((await chatNamed('Alpha')).collection_ids).toHaveLength(2);

  await choose(page.getByRole('combobox', { name: 'Chats to show' }), 'Best');
  await expect(list(page).locator('.row')).toHaveCount(1);
  await pick(page, 'Alpha');
  await bar(page).getByRole('button', { name: 'Remove from "Best"' }).click();
  await expect(page.getByText('No chats in "Best" yet.', { exact: false })).toBeVisible();
  await choose(page.getByRole('combobox', { name: 'Chats to show' }), 'Long');
  await expect(list(page).locator('.row')).toHaveCount(2);
});

test('picked chats go to the trash together', async ({ page }) => {
  await openList(page);
  await page.getByPlaceholder('Search chats').fill('a');
  await page.getByRole('button', { name: 'Select chats' }).click();
  await page.getByPlaceholder('Search chats').fill('mma');
  await bar(page).getByRole('checkbox', { name: 'All shown' }).check();
  await expect(bar(page)).toContainText('1 selected');
  await page.getByPlaceholder('Search chats').fill('');
  await list(page).getByRole('checkbox', { name: 'Select Beta', exact: true }).check();
  await bar(page).getByRole('button', { name: 'Trash selected chats' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Move to trash' }).click();
  await expect(page.getByText('Moved 2 chats to the trash.')).toBeVisible();
  await expect(list(page).locator('.row')).toHaveCount(1);
  expect((await index()).chats.map((c: any) => c.title)).toEqual(['Alpha']);
});

async function twoDevices(browser: Browser): Promise<[Page, Page]> {
  const open = async () => {
    const page = await (await browser.newContext()).newPage();
    await openList(page);
    await choose(page.getByRole('combobox', { name: 'Group chats by' }), 'By folder');
    return page;
  };
  return [await open(), await open()];
}

test('a second device follows, and a stale change is refused', async ({ browser }) => {
  await env.api.post('/api/chat-folders', { name: 'Sea' });
  const [one, two] = await twoDevices(browser);
  await expect(heads(two)).toHaveText([/Sea\s*0/, /No folder\s*3/]);
  await pick(one, 'Alpha');
  await choose(bar(one).getByRole('combobox', { name: 'Move to folder' }), 'Sea');
  await expect(heads(two)).toHaveText([/Sea\s*1/, /No folder\s*2/]);

  // Another device files Beta just before this change lands.
  await pick(two, 'Beta', 'Gamma');
  await two.route('**/api/chats/organize', async (route) => {
    const beta = await chatNamed('Beta');
    const land = await env.api.post<any>('/api/chat-folders', { name: 'Land' });
    await env.api.post('/api/chats/organize', { chats: [{ id: beta.id, base_rev: beta.place_rev }], change: { op: 'move', folder_id: land.id } });
    await route.continue();
  });
  const to = bar(two).getByRole('combobox', { name: 'Move to folder' });
  await choose(to, 'Sea');
  await expect(two.getByText('Something you picked was changed somewhere else', { exact: false })).toBeVisible();
  expect((await chatNamed('Gamma')).folder_id).toBeNull();
  await expect(heads(two)).toHaveText([/Land\s*1/, /Sea\s*1/, /No folder\s*1/]);
  await two.unroute('**/api/chats/organize');
  // The selection is still there, so the same step works now.
  await choose(to, 'Sea');
  await expect(heads(two)).toHaveText([/Land\s*0/, /Sea\s*3/]);
  await one.context().close();
  await two.context().close();
});

test('a character lists its chats with search and sorting', { tag: '@phone' }, async ({ page }) => {
  const beta = await chatNamed('Beta');
  for (const text of ['one', 'two']) await env.api.post(`/api/chats/${beta.id}/messages`, { text });
  await openList(page);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  const who = (await env.api.get<any>('/api/characters')).characters.find((c: any) => c.id === hero).name;
  await page.getByRole('button', { name: `Open ${who}` }).click();
  const card = page.getByRole('dialog', { name: who });
  const titles = card.locator('.chat .t');
  const sort = card.getByRole('combobox', { name: 'Sort chats by' });
  const box = card.locator('.dialog');
  expect(await box.evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
  await choose(sort, 'Length');
  await expect(titles.first()).toHaveText('Beta');
  await choose(sort, 'Name');
  await expect(titles).toHaveText(['Alpha', 'Beta', 'Gamma']);
  await card.getByRole('searchbox', { name: 'Find a chat' }).fill('gam');
  await expect(titles).toHaveText(['Gamma']);
  await titles.first().click();
  await expect(card).toHaveCount(0);
});

test('a list of over 500 chats draws only what is near the screen', async ({ page }) => {
  test.setTimeout(90_000);
  for (let i = 0; i < 520; i += 20)
    await Promise.all(Array.from({ length: 20 }, (_, j) => env.api.post('/api/chats', { character_id: hero, title: `Bulk ${i + j}` })));
  const res = await env.api.raw('GET', '/api/chats/index');
  const body = await res.text();
  expect(JSON.parse(body).chats).toHaveLength(523);
  expect(body.length).toBeLessThan(523 * 400);

  await page.goto(env.server.url);
  await expect(list(page).locator('.row').first()).toBeVisible();
  expect(await list(page).locator('.row').count()).toBeLessThan(60);
  // The oldest chats are at the end, past what one page used to hold.
  await list(page).locator('.vl').evaluate((el) => el.scrollTo(0, el.scrollHeight));
  await row(page, 'Alpha').click();
  // Its tab survives a reload, however old the chat is.
  await page.reload();
  await expect(list(page).locator('.row').first()).toBeVisible();
  await expect(page.getByRole('tab', { name: /Alpha/ })).toBeVisible();
  await page.getByPlaceholder('Search chats').fill('bulk 519');
  await expect(list(page).locator('.row')).toHaveCount(1);
});

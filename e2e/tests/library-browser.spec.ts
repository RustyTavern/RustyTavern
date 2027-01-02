// SPDX-License-Identifier: AGPL-3.0-or-later

// The library browser (LIB-16): grid and gallery, creator pages, private
// notes and collections, on a second device too, and with 2,400 cards.

import { type Browser, expect, type Locator, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { choose } from '../lib/select.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
const ids: Record<string, number> = {};

test.beforeAll(async () => {
  env = await seededServer('library-browser', { cards: 3, chats: 1, quickReplies: false });
  for (const [name, creator] of [['Ann', 'Mira'], ['Bo', 'mira'], ['Cy', 'Miranda'], ['Di', '']]) {
    const r = await env.api.post<any>('/api/characters', { fields: creator ? { name, creator } : { name } });
    ids[name!] = r.id;
  }
});

test.beforeEach(async () => {
  for (const c of (await shelves()).collections)
    await env.api.post('/api/trash/delete', { kind: 'character_collection', id: c.id, base_rev: c.rev });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const shelves = () => env.api.get<any>('/api/characters/shelves');
const placeOf = async (name: string) => (await shelves()).places.find((p: any) => p.character_id === ids[name]);
const note = (name: string) => env.api.get<any>(`/api/characters/${ids[name]}/note`);

async function openLibrary(page: Page) {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await expect(tile(page, 'Ann')).toBeVisible();
}

const tile = (page: Page, name: string) => page.getByRole('button', { name: `Open ${name}`, exact: true });
const tiles = (page: Page) => page.locator('.tile:visible');
const bar = (page: Page) => page.getByRole('toolbar', { name: 'Selected characters' });

async function answer(page: Page, name: string) {
  const box = page.getByRole('alertdialog').or(page.getByRole('dialog')).last().getByRole('textbox');
  await box.fill(name);
  await box.press('Enter');
}

async function pick(page: Page, ...names: string[]) {
  await page.getByRole('button', { name: 'Select characters' }).click();
  for (const name of names) await page.getByRole('checkbox', { name: `Select ${name}`, exact: true }).click();
  await expect(bar(page)).toContainText(`${names.length} selected`);
}

async function openEditor(page: Page, name: string): Promise<Locator> {
  await tile(page, name).click();
  await page.getByRole('dialog', { name }).getByRole('button', { name: 'Edit' }).click();
  const box = page.getByRole('textbox', { name: 'Private notes' });
  await expect(box).toBeEnabled();
  return box;
}

const save = (page: Page) => page.getByRole('button', { name: 'Save', exact: true });

test('the gallery shows larger pictures and this device remembers it', { tag: '@phone' }, async ({ page, browser }) => {
  await openLibrary(page);
  // The seeded cards have pictures; the ones made above do not.
  await page.getByRole('searchbox', { name: 'Search characters' }).fill((await env.api.get<any>('/api/characters')).characters.find((c: any) => c.image).name);
  const picture = page.locator('.tile img').first();
  await expect(picture).toHaveAttribute('src', /\/list$/);
  const small = (await picture.boundingBox())!.width;
  await page.getByRole('button', { name: 'Show the gallery' }).click();
  await expect(picture).toHaveAttribute('src', /\/gallery$/);
  expect((await picture.boundingBox())!.width).toBeGreaterThan(small * 1.4);
  await expect.poll(() => picture.evaluate((i: HTMLImageElement) => i.complete && i.naturalWidth > 0)).toBe(true);

  await page.reload();
  await expect(page.getByRole('button', { name: 'Show the grid' })).toBeVisible();
  await expect(picture).toHaveAttribute('src', /\/gallery$/);
  // Another device keeps its own choice.
  const other = await (await browser.newContext()).newPage();
  await openLibrary(other);
  await expect(other.getByRole('button', { name: 'Show the gallery' })).toBeVisible();
  await other.context().close();
  await page.getByRole('button', { name: 'Show the grid' }).click();
  await expect(picture).toHaveAttribute('src', /\/list$/);
});

test('a creator page lists that creator, from a card, the gallery and the editor', { tag: '@phone' }, async ({ page }) => {
  await openLibrary(page);
  await tile(page, 'Ann').click();
  await page.getByRole('dialog', { name: 'Ann' }).getByRole('button', { name: 'by Mira' }).click();
  await expect(page.getByRole('heading', { name: 'Cards by Mira' })).toBeVisible();
  // Any case, but not another creator whose name starts the same.
  await expect(tiles(page).locator('.name')).toHaveText(['Ann', 'Bo']);
  await tile(page, 'Bo').click();
  await expect(page.getByRole('dialog', { name: 'Bo' })).toBeVisible();
  await page.getByRole('dialog', { name: 'Bo' }).getByRole('button', { name: 'Edit' }).click();
  await page.getByRole('button', { name: 'More by mira' }).click();
  await expect(page.getByRole('heading', { name: 'Cards by Mira' })).toBeVisible();
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Cards by Mira' })).toBeVisible();

  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: 'Show the gallery' }).click();
  await page.getByRole('searchbox', { name: 'Search characters' }).fill('miranda');
  await page.getByRole('button', { name: 'by Miranda' }).click();
  await expect(tiles(page).locator('.name')).toHaveText(['Cy']);
});

test('a private note is kept, shown on the card and not exported', { tag: '@phone' }, async ({ page }) => {
  await openLibrary(page);
  const box = await openEditor(page, 'Ann');
  await box.fill('Likes rain.\nAsk about the boat.');
  await save(page).click();
  await expect(page.getByText('Saved.')).toBeVisible();
  await expect(save(page)).toBeDisabled();
  await page.reload();
  await expect(box).toHaveValue('Likes rain.\nAsk about the boat.');
  const card = await (await env.api.raw('GET', `/api/characters/${ids.Ann}/export?format=json`)).text();
  expect(card).toContain('Ann');
  expect(card).not.toContain('boat');

  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await tile(page, 'Ann').click();
  await expect(page.getByRole('dialog', { name: 'Ann' }).getByText('Ask about the boat.')).toBeVisible();
});

test('closing the editor asks before an unsaved note is lost', async ({ page }) => {
  await openLibrary(page);
  await (await openEditor(page, 'Di')).fill('Do not lose me');
  await page.locator('.bar .tab', { hasText: 'Di' }).getByRole('button', { name: 'Close' }).click();
  await page.getByRole('alertdialog').or(page.getByRole('dialog')).last().getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('tab', { name: /Di/ })).toHaveCount(0);
  expect((await note('Di')).text).toBe('Do not lose me');
});

test('picked characters go into collections, which filter the library', { tag: '@phone' }, async ({ page }) => {
  await openLibrary(page);
  await pick(page, 'Ann', 'Cy');
  await choose(bar(page).getByRole('combobox', { name: 'Add to collection' }), 'New collection…');
  await answer(page, 'Sailors');
  await expect(page.getByText('Added 2 characters to "Sailors".')).toBeVisible();
  await expect(bar(page)).toHaveCount(0);

  // A second one, from the card.
  await tile(page, 'Ann').click();
  const card = page.getByRole('dialog', { name: 'Ann' });
  await choose(card.getByRole('combobox', { name: 'Add to collection' }), 'New collection…');
  await answer(page, 'Best');
  await expect(card.getByRole('button', { name: 'Remove from "Best"' })).toBeVisible();
  await expect(card.getByRole('button', { name: 'Remove from "Sailors"' })).toBeVisible();
  await card.getByRole('button', { name: 'Close' }).click();

  const show = page.getByRole('combobox', { name: 'Characters to show' });
  await choose(show, 'Sailors');
  await expect(tiles(page).locator('.name')).toHaveText(['Ann', 'Cy']);
  await page.reload();
  await expect(tiles(page).locator('.name')).toHaveText(['Ann', 'Cy']);
  await pick(page, 'Cy');
  await bar(page).getByRole('button', { name: 'Remove from "Sailors"' }).click();
  await expect(tiles(page).locator('.name')).toHaveText(['Ann']);

  // Renaming keeps it, deleting it keeps the characters.
  await page.getByRole('button', { name: 'Collections', exact: true }).click();
  const dlg = page.getByRole('dialog', { name: 'Collections' });
  await dlg.getByRole('button', { name: 'Rename Sailors' }).click();
  await answer(page, 'Crew');
  await expect(dlg.getByText('Crew')).toBeVisible();
  await dlg.getByRole('button', { name: 'Delete Crew' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Move to trash' }).click();
  await expect(dlg.getByText('Crew')).toHaveCount(0);
  await dlg.getByRole('button', { name: 'Close' }).click();
  await expect(tiles(page)).toHaveCount(7);
  await expect(page.locator('.lib')).toHaveJSProperty('scrollLeft', 0);
});

async function device(browser: Browser): Promise<Page> {
  const page = await (await browser.newContext()).newPage();
  await openLibrary(page);
  return page;
}

test('a second device follows collections, and a stale change is refused', async ({ browser }) => {
  const sea = await env.api.post<any>('/api/character-collections', { name: 'Sea' });
  const one = await device(browser);
  const two = await device(browser);
  await choose(two.getByRole('combobox', { name: 'Characters to show' }), 'Sea');
  await expect(two.getByText('No characters in "Sea" yet.', { exact: false })).toBeVisible();
  await pick(one, 'Ann');
  await choose(bar(one).getByRole('combobox', { name: 'Add to collection' }), 'Sea');
  await expect(tiles(two).locator('.name')).toHaveText(['Ann']);

  // Another device collects Bo just before this change lands.
  await pick(one, 'Bo', 'Di');
  await one.route('**/api/characters/collect', async (route) => {
    const rev = (await placeOf('Bo'))?.place_rev ?? 0;
    await env.api.post('/api/characters/collect', { characters: [{ id: ids.Bo, base_rev: rev }], collection_id: sea.id, add: true });
    await route.continue();
  });
  const to = bar(one).getByRole('combobox', { name: 'Add to collection' });
  await choose(to, 'Sea');
  await expect(one.getByText('were changed somewhere else, so nothing was changed', { exact: false })).toBeVisible();
  await expect(tiles(two).locator('.name')).toHaveText(['Ann', 'Bo']);
  await one.unroute('**/api/characters/collect');
  await choose(to, 'Sea');
  await expect(tiles(two).locator('.name')).toHaveText(['Ann', 'Bo', 'Di']);
  await one.context().close();
  await two.context().close();
});

test('a note saved on two devices loses neither text', async ({ browser }) => {
  const one = await device(browser);
  const two = await device(browser);
  const a = await openEditor(one, 'Cy');
  const b = await openEditor(two, 'Cy');
  await a.fill('from one');
  await save(one).click();
  await expect(b).toHaveValue('from one');

  await b.fill('from two');
  await a.fill('from one again');
  await save(one).click();
  await expect(two.getByRole('alert')).toContainText('from one again');
  await expect(b).toHaveValue('from two');
  await save(two).click();
  await expect(a).toHaveValue('from two');
  await expect(two.getByRole('alert')).toHaveCount(0);
  expect((await note('Cy')).text).toBe('from two');
  await one.context().close();
  await two.context().close();
});

test('2,400 cards stay quick in both views', async ({ page }) => {
  test.setTimeout(120_000);
  const { total } = await env.api.get<any>('/api/characters');
  for (let i = total; i < 2400; i += 40)
    await Promise.all(
      Array.from({ length: Math.min(40, 2400 - i) }, (_, j) => env.api.post('/api/characters', { fields: { name: `Bulk ${String(i + j).padStart(4, '0')}`, creator: 'Factory' } })),
    );
  await openLibrary(page);
  await expect(page.getByText('2,400 characters')).toBeVisible();
  expect(await tiles(page).count()).toBeLessThan(150);

  // Collect all of them at once, then filter by it.
  await page.getByRole('button', { name: 'Select characters' }).click();
  await bar(page).getByRole('checkbox', { name: 'All shown' }).check();
  await choose(bar(page).getByRole('combobox', { name: 'Add to collection' }), 'New collection…');
  await answer(page, 'Everyone');
  await expect(page.getByText('Added 2,400 characters to "Everyone".')).toBeVisible();
  const list = await (await env.api.raw('GET', '/api/characters/shelves')).text();
  expect(list.length).toBeLessThan(2400 * 80);

  await page.getByRole('button', { name: 'Show the gallery' }).click();
  await choose(page.getByRole('combobox', { name: 'Characters to show' }), 'Everyone');
  expect(await tiles(page).count()).toBeLessThan(60);
  await page.locator('.grid .vl').evaluate((el) => el.scrollTo(0, el.scrollHeight));
  await expect(tile(page, 'Di')).toHaveCount(1);
  await page.getByRole('searchbox', { name: 'Search characters' }).fill('bulk 2399');
  await expect(tiles(page)).toHaveCount(1);
});

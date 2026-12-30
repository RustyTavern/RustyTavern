// SPDX-License-Identifier: AGPL-3.0-or-later

// Regex scripts (PRM-07) through the UI: write one with the test box, see
// a bad pattern refused, send a message it changes, import SillyTavern
// scripts in order, switch one off, and allow a card's scripts.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { openSettings } from '../lib/settings.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let kobold: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('regex', { cards: 2, chats: 1, quickReplies: false });
  kobold = await startFakeModel({ kind: 'kobold', reply: 'Noted.', delayMs: 5 });
  await env.api.addConnection(kobold.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await kobold?.close();
  cleanScratch();
});

async function openPage(page: Page) {
  await page.goto(env.server.url);
  await openSettings(page, 'Regex scripts');
  await expect(page.getByRole('heading', { name: 'Regex scripts', level: 1 })).toBeVisible();
}

const userScripts = async () => {
  const v = await env.api.get<{ entries: Record<string, { value: any }> }>('/api/settings?scope=user');
  return Object.entries(v.entries)
    .filter(([k]) => k.startsWith('regex_script.'))
    .map(([key, e]) => ({ key, ...e.value }))
    .sort((a, b) => a.order - b.order);
};

test('a script written with the test box changes what the user sends', async ({ page }) => {
  await openPage(page);
  await page.getByRole('button', { name: 'Add script' }).click();
  await page.getByRole('textbox', { name: 'Name' }).fill('Cats to dogs');
  const pattern = page.getByRole('textbox', { name: 'Pattern' });
  await pattern.fill('(');
  await page.getByRole('textbox', { name: 'Sample text' }).fill('A cat and a Cat.');
  await expect(page.getByRole('alert')).toContainText('The pattern is not valid');
  await expect(page.getByRole('button', { name: 'Save' })).toBeDisabled();

  await pattern.fill('cat');
  await page.getByRole('checkbox', { name: 'Ignore case (i)' }).check();
  await page.getByRole('textbox', { name: 'Replace with' }).fill('dog');
  await page.getByRole('checkbox', { name: 'Your messages' }).check();
  await page.getByRole('checkbox', { name: 'Model replies' }).uncheck();
  await expect(page.getByTestId('regex-result')).toHaveText('A dog and a dog.');
  await expect(page.getByText('Changes the message before it is saved.')).toBeVisible();
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('/cat/gi → dog')).toBeVisible();

  const [saved] = await userScripts();
  expect(saved).toMatchObject({ name: 'Cats to dogs', pattern: 'cat', flags: 'gi', on_input: true, on_output: false, prompt_only: false });

  // Send in a chat: the stored message is the replaced text.
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).first().click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('My cat sleeps.');
  await page.locator('button.send').click();
  await expect(page.getByText('My dog sleeps.', { exact: true })).toBeVisible();
  const chats = await env.api.get<any[]>('/api/chats');
  const chat = chats.find((c) => c.members.includes('Seed 000'));
  const full = JSON.stringify(await env.api.get<any>(`/api/chats/${chat.id}`));
  expect(full).toContain('My dog sleeps.');
  expect(full).not.toContain('My cat sleeps.');
});

test('SillyTavern scripts import in order, can be moved and switched off', async ({ page }) => {
  await openPage(page);
  const file = [
    { id: 'st-one', scriptName: 'Strip OOC', findRegex: '/\\(OOC:[^)]*\\)/g', replaceString: '', placement: [1, 2], promptOnly: true },
    { id: 'st-two', scriptName: 'Look ahead', findRegex: '/a(?=b)/g', placement: [2] },
  ];
  await page.locator('input[type=file]').setInputFiles({ name: 'regex.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(file)) });
  await expect(page.getByText(/1 script imported\..*Left out: Look ahead: The pattern is not valid/)).toBeVisible();
  const items = page.locator('ul.scripts > li');
  await expect(items).toHaveCount(2);
  await expect(items.nth(1)).toContainText('Strip OOC');
  await expect(items.nth(1)).toContainText('Prompt only');
  await expect(items.nth(1)).toContainText('SillyTavern');

  await page.getByRole('button', { name: 'Move Strip OOC up' }).click();
  await expect(items.nth(0)).toContainText('Strip OOC');
  await expect.poll(async () => (await userScripts()).map((s) => s.name)).toEqual(['Strip OOC', 'Cats to dogs']);

  await items.nth(1).getByRole('checkbox', { name: 'On' }).uncheck();
  await expect.poll(async () => (await userScripts())[1].enabled).toBe(false);
});

test("a card's scripts are listed and join the character's only once allowed", async ({ page }) => {
  const created = await env.api.post<{ id: number }>('/api/characters', {
    fields: {
      name: 'Mira',
      first_mes: 'Hello.',
      extensions: { regex_scripts: [{ id: 'mira-1', scriptName: 'Shout', findRegex: '/hello/g', replaceString: 'HELLO', placement: [1] }] },
    },
  });
  await openPage(page);
  await page.getByRole('tab', { name: 'A character' }).click();
  await page.getByRole('searchbox', { name: 'Search characters' }).fill('Mira');
  await page.getByRole('option', { name: 'Mira' }).click();
  await expect(page.getByText('This card comes with 1 script.')).toBeVisible();
  await expect(page.getByText('No scripts here yet.')).toBeVisible();
  await page.getByRole('button', { name: 'Allow card scripts' }).click();
  await expect(page.getByText('1 card script added.')).toBeVisible();
  await expect(page.locator('ul.scripts > li')).toContainText('Shout');
  await expect(page.locator('ul.scripts > li')).toContainText('From the card');
  await expect(page.getByText('This card comes with 1 script.')).toHaveCount(0);
  const own = await env.api.get<any>(`/api/settings?scope=character:${created.id}`);
  expect(own.entries['regex_script.mira-1'].value.origin).toBe('card');
});

test("a card's scripts answered late are not offered on another character (#1056)", async ({ page }) => {
  const make = async (name: string, fields: object = {}) => (await env.api.post<{ id: number }>('/api/characters', { fields: { name, first_mes: 'Hello.', ...fields } })).id;
  const anna = await make('Slow Anna', { extensions: { regex_scripts: [{ id: 'anna-1', scriptName: 'Anna only', findRegex: '/a/g', replaceString: 'b', placement: [1] }] } });
  await make('Slow Berta');
  const pick = async (name: string) => {
    await page.getByRole('searchbox', { name: 'Search characters' }).fill(name);
    await page.getByRole('option', { name }).click();
  };
  await openPage(page);
  await page.getByRole('tab', { name: 'A character' }).click();

  // Anna's answer is held until Berta is shown.
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  // Only Anna's answer is held, so Berta's comes first.
  let asked = false;
  await page.route(`**/api/regex/card/${anna}`, async (route) => {
    asked = true;
    await held;
    await route.continue();
  });
  await pick('Slow Anna');
  await expect.poll(() => asked).toBe(true);
  await page.getByRole('button', { name: 'Other character' }).click();
  await pick('Slow Berta');
  await expect(page.getByText('No scripts here yet.')).toBeVisible();
  release();
  await page.waitForTimeout(500);
  await expect(page.getByText(/This card comes with/)).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Allow card scripts' })).toHaveCount(0);
});

test("a save answered late does not show one character's script on another (#959)", async ({ page }) => {
  const make = async (name: string) => (await env.api.post<{ id: number }>('/api/characters', { fields: { name, first_mes: 'Hello.' } })).id;
  const first = await make('Late Anna');
  const second = await make('Late Berta');
  const script = { name: 'Only Anna', pattern: 'a', flags: 'g', replacement: 'b', on_input: false, on_output: true, prompt_only: false, enabled: true, order: 0 };
  await env.api.post('/api/settings', { op_id: 'late-anna', changes: [{ scope: `character:${first}`, key: 'regex_script.late', value: script, base_rev: 0 }] });

  const pick = async (name: string) => {
    await page.getByRole('searchbox', { name: 'Search characters' }).fill(name);
    await page.getByRole('option', { name }).click();
  };
  // The change's own event, when it comes before the answer, hides the bug. So
  // this page hears no events, like one whose stream has dropped.
  await page.addInitScript(() => Reflect.deleteProperty(window, 'SharedWorker'));
  await page.route('**/api/events*', (route) => route.abort());
  await openPage(page);
  await page.getByRole('tab', { name: 'A character' }).click();
  await pick('Late Anna');
  const items = page.locator('ul.scripts > li');
  await expect(items).toContainText('Only Anna');

  // The save is stored, and its answer held back until the other character is shown.
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  await page.route('**/api/settings', async (route) => {
    if (route.request().method() !== 'POST') return route.continue();
    const response = await route.fetch();
    await held;
    await route.fulfill({ response });
  });
  await items.getByRole('checkbox', { name: 'On' }).uncheck();
  await page.getByRole('button', { name: 'Other character' }).click();
  await pick('Late Berta');
  await expect(page.getByText('No scripts here yet.')).toBeVisible();
  const add = page.getByRole('button', { name: 'Add script' });
  await expect(add).toBeDisabled();
  release();
  // It is on again once the page has taken the answer.
  await expect(add).toBeEnabled();
  await expect(items).toHaveCount(0);
  const stored = async (id: number) => (await env.api.get<any>(`/api/settings?scope=character:${id}`)).entries;
  expect((await stored(first))['regex_script.late'].value.enabled).toBe(false);
  expect(await stored(second)).toEqual({});
});

test.describe('changing character while a change is on its way (#1041)', () => {
  const script = { pattern: 'a', flags: 'g', replacement: 'b', on_input: false, on_output: true, prompt_only: false, enabled: true };
  const stored = async (id: number) => (await env.api.get<any>(`/api/settings?scope=character:${id}`)).entries;

  /** Two new characters; the first has the scripts named, in that order. */
  async function twoCharacters(tag: string, names: string[]) {
    const make = async (name: string) => (await env.api.post<{ id: number }>('/api/characters', { fields: { name, first_mes: 'Hello.' } })).id;
    const first = await make(`${tag} Anna`);
    const second = await make(`${tag} Berta`);
    const changes = names.map((name, order) => ({ scope: `character:${first}`, key: `regex_script.${name.toLowerCase()}`, value: { ...script, name, order }, base_rev: 0 }));
    await env.api.post('/api/settings', { op_id: `${tag}-scripts`, changes });
    return { first, second };
  }

  async function pick(page: Page, name: string) {
    await page.getByRole('searchbox', { name: 'Search characters' }).fill(name);
    await page.getByRole('option', { name }).click();
  }

  async function openCharacter(page: Page, name: string) {
    await openPage(page);
    await page.getByRole('tab', { name: 'A character' }).click();
    await pick(page, name);
  }

  test('Undo gives a deleted script back to the character it was on', async ({ page }) => {
    const { first, second } = await twoCharacters('Undo', ['Kept']);
    await openCharacter(page, 'Undo Anna');
    const items = page.locator('ul.scripts > li');
    await items.getByRole('button', { name: 'Delete' }).click();
    const undo = page.getByRole('button', { name: 'Undo', exact: true });
    await expect(undo).toBeVisible();
    expect(await stored(first)).toEqual({});

    await page.getByRole('button', { name: 'Other character' }).click();
    await pick(page, 'Undo Berta');
    await expect(page.getByText('No scripts here yet.')).toBeVisible();
    await undo.click();
    await expect.poll(async () => (await stored(first))['regex_script.kept']?.value.name).toBe('Kept');
    expect(await stored(second)).toEqual({});
    await expect(items).toHaveCount(0);

    await page.getByRole('button', { name: 'Other character' }).click();
    await pick(page, 'Undo Anna');
    await expect(items).toContainText('Kept');
  });

  test('Undo gives a deleted global script back to the global list', async ({ page }) => {
    const { second } = await twoCharacters('Global', ['Other']);
    await env.api.post('/api/settings', { op_id: 'global-undo', changes: [{ scope: 'user', key: 'regex_script.everywhere', value: { ...script, name: 'Everywhere', order: 99 }, base_rev: 0 }] });
    await openPage(page);
    const item = page.locator('ul.scripts > li').filter({ hasText: 'Everywhere' });
    await item.getByRole('button', { name: 'Delete' }).click();
    await expect(item).toHaveCount(0);
    await page.getByRole('tab', { name: 'A character' }).click();
    await pick(page, 'Global Berta');
    await expect(page.getByText('No scripts here yet.')).toBeVisible();
    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await expect.poll(async () => (await userScripts()).map((s) => s.name)).toContain('Everywhere');
    expect(await stored(second)).toEqual({});
  });

  test('a move goes on with the character it began on', async ({ page }) => {
    const { first, second } = await twoCharacters('Move', ['One', 'Two']);
    await openCharacter(page, 'Move Anna');
    const items = page.locator('ul.scripts > li');
    await expect(items).toHaveCount(2);

    // The move saves one script after the other. The first answer is held
    // back until the other character is shown.
    let release = () => {};
    const held = new Promise<void>((done) => (release = done));
    await page.route('**/api/settings', async (route) => {
      if (route.request().method() !== 'POST') return route.continue();
      const response = await route.fetch();
      await held;
      await route.fulfill({ response });
    });
    await page.getByRole('button', { name: 'Move Two up' }).click();
    await page.getByRole('button', { name: 'Other character' }).click();
    await pick(page, 'Move Berta');
    await expect(page.getByText('No scripts here yet.')).toBeVisible();
    release();
    await expect(page.getByRole('button', { name: 'Add script' })).toBeEnabled();
    const orders = Object.values(await stored(first)).map((e: any) => [e.value.name, e.value.order]);
    expect(Object.fromEntries(orders)).toEqual({ One: 1, Two: 0 });
    expect(await stored(second)).toEqual({});
  });
});

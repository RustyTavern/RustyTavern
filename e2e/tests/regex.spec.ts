// SPDX-License-Identifier: AGPL-3.0-or-later

// Regex scripts (PRM-07) through the UI: write one with the test box, see
// a bad pattern refused, send a message it changes, import SillyTavern
// scripts in order, switch one off, and allow a card's scripts.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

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
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.getByRole('button', { name: 'Regex scripts…' }).click();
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

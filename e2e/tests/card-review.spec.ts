// SPDX-License-Identifier: AGPL-3.0-or-later

// Card review (LIB-17, #75): the model's findings show in the character
// editor, change nothing until accepted, and an accepted one is a new card
// version that Undo takes back. Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

const DESCRIPTION = 'Mara is 30 years old. At 40 she joined the guard.';
const ANSWER = JSON.stringify([
  { kind: 'contradiction', problem: 'She joined at 40 but is 30.', field: 'description', find: 'is 30 years old', replace: 'is 45 years old' },
  { kind: 'missing', problem: 'Nothing says where the chat takes place.', field: 'scenario', find: '', replace: 'At the north gate.' },
  { kind: 'problem', problem: 'The guard is never named.', field: 'description' },
]);

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('card-review', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ reply: ANSWER, delayMs: 1 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

test.beforeEach(() => {
  model.requests.length = 0;
  model.setReply(ANSWER);
  model.setDelay(1);
});

const card = (id: number) => env.api.get<any>(`/api/characters/${id}`);
const panel = (page: Page) => page.getByRole('region', { name: 'Card review' });

/** A new character, open in the editor. */
async function open(page: Page, name: string): Promise<number> {
  const { id } = await env.api.post<any>('/api/characters', { fields: { name, description: DESCRIPTION, first_mes: 'Halt.' } });
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: `Open ${name}` }).click();
  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  await expect(panel(page)).toBeVisible();
  return id;
}

test('a suggestion changes the card only when accepted @phone', async ({ page }) => {
  const id = await open(page, 'Mara');
  const before = await card(id);
  await panel(page).getByRole('button', { name: 'Review this card' }).click();
  const items = panel(page).getByRole('listitem');
  await expect(items).toHaveCount(3);
  await expect(panel(page)).toContainText('Empty: Personality, Example messages.');
  expect(model.requests[0].prompt).toContain(DESCRIPTION);
  expect(await card(id)).toEqual(before);
  // Advice alone has nothing to accept.
  await expect(items.nth(2).getByRole('button', { name: 'Accept' })).toHaveCount(0);

  await items.nth(0).getByRole('button', { name: 'Accept' }).click();
  await expect(items).toHaveCount(2);
  const description = page.getByRole('textbox', { name: 'Description' });
  await expect(description).toHaveValue('Mara is 45 years old. At 40 she joined the guard.');
  const after = await card(id);
  expect(after.versions).toHaveLength(before.versions.length + 1);
  expect(after.versions[0].reason).toBe('review');

  // The review is on the server: a reload shows it as it was left.
  await page.reload();
  await expect(items).toHaveCount(2);
  await items.nth(0).getByRole('button', { name: 'Accept' }).click();
  await expect(page.getByRole('textbox', { name: 'Scenario' })).toHaveValue('At the north gate.');
  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(page.getByRole('textbox', { name: 'Scenario' })).toHaveValue('');
  expect((await card(id)).fields.scenario).toBeUndefined();

  await items.nth(0).getByRole('button', { name: 'Dismiss' }).click();
  await expect(panel(page)).toContainText('Every finding is handled.');
  await panel(page).getByRole('button', { name: 'Close review' }).click();
  await expect(panel(page).getByRole('button', { name: 'Review this card' })).toBeVisible();
});

test('unsaved text is reviewed, and saved before a suggestion is accepted', async ({ page }) => {
  const id = await open(page, 'Ilse');
  await page.getByRole('textbox', { name: 'Personality' }).fill('Stern but fair.');
  await panel(page).getByRole('button', { name: 'Review this card' }).click();
  const first = panel(page).getByRole('listitem').first();
  await expect(first).toBeVisible();
  expect(model.requests[0].prompt).toContain('Stern but fair.');
  expect((await card(id)).fields.personality).toBeUndefined();
  await expect(first.getByRole('button', { name: 'Accept' })).toBeDisabled();
  await panel(page).getByRole('button', { name: 'Save' }).click();
  await first.getByRole('button', { name: 'Accept' }).click();
  await expect.poll(async () => (await card(id)).fields.description).toContain('is 45 years old');
  expect((await card(id)).fields.personality).toBe('Stern but fair.');
});

test('a running review shows in the queue and can be stopped, and a bad answer is explained', async ({ page }) => {
  const id = await open(page, 'Tove');
  model.setReply('What a lovely card, I would not change a single word of it.');
  model.setDelay(500);
  await panel(page).getByRole('button', { name: 'Review this card' }).click();
  await expect(panel(page).getByRole('status')).toHaveText('Reviewing…');
  await page.getByRole('button', { name: /^Queue/ }).first().click();
  const row = page.locator('.queue li').filter({ hasText: 'Card review' });
  await expect(row).toContainText('Tove');
  await row.getByRole('button', { name: 'Tove' }).click();
  await panel(page).getByRole('button', { name: 'Stop' }).click();
  await expect(panel(page)).toContainText('The review stopped early.');

  model.setDelay(1);
  await panel(page).getByRole('button', { name: 'Review again' }).click();
  await expect(panel(page)).toContainText('cannot be read as suggestions');
  expect((await card(id)).fields.description).toBe(DESCRIPTION);
});

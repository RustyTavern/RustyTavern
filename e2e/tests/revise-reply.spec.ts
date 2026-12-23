// SPDX-License-Identifier: AGPL-3.0-or-later

// Revising the last reply with an instruction (AST-07, #187): it starts from
// the text shown, manual edits included, and becomes a new swipe next to the
// original. Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

const REPLY = 'The gate stays shut.';
const EDITED = 'The iron gate stays shut, and she laughs.';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('revise-reply', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ reply: REPLY });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

test.beforeEach(() => {
  model.requests.length = 0;
});

const prompts = () => model.requests.map((r) => r.prompt as string);
const box = (page: Page) => page.getByRole('textbox', { name: 'Message', exact: true });
const last = (page: Page) => page.locator('article.msg').last();
const count = (page: Page) => last(page).locator('.swipes .muted');
const panel = (page: Page) => page.getByRole('group', { name: 'What to change in this reply' });

/** Opens a new chat with one exchange, its reply shown last, and returns the chat's id. */
async function open(page: Page): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const c = await env.api.post<any>('/api/chats', { op_id: `revise-${Date.now()}-${Math.random()}`, character_id: character });
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  // Newest chat first.
  await page.locator('.list .row').first().click();
  await box(page).fill('Open up!');
  await page.locator('button.send').click();
  await expect(last(page)).toContainText(REPLY);
  await expect(page.locator('button.send')).toBeEnabled();
  model.requests.length = 0;
  return c.chat_id;
}

async function act(page: Page, name: string) {
  await last(page).getByRole('button', { name: 'Message actions' }).click();
  await last(page).getByRole('button', { name, exact: true }).click();
}

const lastMessage = async (id: number) => ((await env.api.get<any>(`/api/chats/${id}`)).messages as any[]).at(-1);

test('a revision starts from the edited reply and keeps the original', { tag: '@phone' }, async ({ page }) => {
  await open(page);
  await act(page, 'Edit');
  await page.getByRole('textbox', { name: 'Edit message' }).fill(EDITED);
  await page.getByRole('textbox', { name: 'Edit message' }).press('Control+Enter');
  await expect(last(page)).toContainText(EDITED);

  await act(page, 'Revise with an instruction');
  await panel(page).getByRole('textbox').fill('Make it shorter.');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width);
  await panel(page).getByRole('button', { name: 'Revise', exact: true }).click();

  await expect(count(page)).toHaveText('2/2');
  await expect(last(page)).toContainText(REPLY);
  await expect(panel(page)).toHaveCount(0);
  expect(prompts()).toHaveLength(1);
  expect(prompts()[0]).toContain(EDITED);
  expect(prompts()[0]).toContain('Make it shorter.');

  await last(page).getByRole('button', { name: /previous/i }).click();
  await expect(count(page)).toHaveText('1/2');
  await expect(last(page)).toContainText(EDITED);
});

test('/revise does the same from the message box', async ({ page }) => {
  await open(page);
  await box(page).fill('/revise She is angrier.');
  await box(page).press('Enter');
  await expect(count(page)).toHaveText('2/2');
  await expect(box(page)).toHaveValue('');
  expect(prompts()).toHaveLength(1);
  expect(prompts()[0]).toContain(REPLY);
  expect(prompts()[0]).toContain('She is angrier.');
});

test('a reply changed elsewhere is shown before it is revised', async ({ page }) => {
  const id = await open(page);
  await act(page, 'Revise with an instruction');
  await panel(page).getByRole('textbox').fill('Add rain.');
  // The request leaves with the revision this page last saw, and another
  // device's edit gets there first.
  await page.route('**/generate', async (route) => {
    const m = await lastMessage(id);
    await env.api.post(`/api/messages/${m.id}/edit`, { base_rev: m.rev, text: EDITED });
    await route.continue();
  }, { times: 1 });
  await panel(page).getByRole('button', { name: 'Revise', exact: true }).click();
  await expect(page.getByText('This reply was changed on another device or tab.')).toBeVisible();
  await expect(last(page)).toContainText(EDITED);
  expect(prompts()).toHaveLength(0);
  expect((await lastMessage(id)).swipe_count).toBe(1);

  // What was typed is still there, and works on the version now shown.
  await expect(panel(page).getByRole('textbox')).toHaveValue('Add rain.');
  await panel(page).getByRole('button', { name: 'Revise', exact: true }).click();
  await expect(count(page)).toHaveText('2/2');
  expect(prompts()[0]).toContain(EDITED);
  expect(prompts()[0]).toContain('Add rain.');
});

/** Locks the open chat to a connection whose backend is gone, then revises:
 *  the attempt fails and leaves its own swipe on top. */
async function failRevision(page: Page, name: string) {
  const dead = await startFakeModel({ reply: 'never' });
  await env.api.addConnection(dead.url, { name });
  await page.reload();
  await page.getByTestId('chat-connection').click();
  const dialog = page.getByRole('dialog', { name: 'Connection and preset' });
  await choose(dialog.getByRole('combobox', { name: 'Connection for This chat' }), name);
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(page.getByTestId('chat-connection')).toContainText(name);
  await dead.close();
  await box(page).fill('/revise Add snow.');
  await box(page).press('Enter');
  await expect(page.locator('.gen-error')).toContainText(name);
  await expect(count(page)).toHaveText('2/2');
}

test('trying a failed revision on the default connection starts from the original', async ({ page }) => {
  await open(page);
  await failRevision(page, 'Gone');
  await page.locator('.gen-error').getByRole('button', { name: /^Reply with/ }).click();
  await expect(count(page)).toHaveText('3/3');
  await expect(last(page)).toContainText(REPLY);
  expect(prompts()).toHaveLength(1);
  expect(prompts()[0]).toContain(REPLY);
  expect(prompts()[0]).toContain('Add snow.');
});

test('after swipes were removed, trying again revises the one shown', async ({ page }) => {
  const id = await open(page);
  await failRevision(page, 'Gone too');
  // Another device removes the failed swipe.
  const m = await lastMessage(id);
  await env.api.post(`/api/messages/${m.id}/swipes/delete`, { base_rev: m.rev, index: 1 });
  await expect(count(page)).toHaveText('1/1');
  await page.locator('.gen-error').getByRole('button', { name: /^Reply with/ }).click();
  await expect(count(page)).toHaveText('2/2');
  expect(prompts()).toHaveLength(1);
  expect(prompts()[0]).toContain(REPLY);
});

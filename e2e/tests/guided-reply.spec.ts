// SPDX-License-Identifier: AGPL-3.0-or-later

// An instruction for the next reply (AST-01, #97): it goes with one reply
// or one "Write my reply", shows in the prompt inspector, and never becomes
// a chat message. Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

const REPLY = 'The gate stays shut.';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('guided-reply', { cards: 1, chats: 0, quickReplies: false });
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

const texts = async (id: number) =>
  ((await env.api.get<any>(`/api/chats/${id}`)).messages as any[]).map((m) => m.parts[0].content as string);

const prompts = () => model.requests.map((r) => r.prompt as string);

/** Opens a new chat and returns its id. */
async function open(page: Page): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const c = await env.api.post<any>('/api/chats', { op_id: `guided-${Date.now()}-${Math.random()}`, character_id: character });
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  // Newest chat first.
  await page.locator('.list .row').first().click();
  await expect(message(page)).toBeVisible();
  return c.chat_id;
}

const message = (page: Page) => page.getByRole('textbox', { name: 'Message', exact: true });
const bar = (page: Page) => page.getByRole('group', { name: 'Instruction for the next reply' });

async function menu(page: Page, item: string | RegExp) {
  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: item }).click();
}

async function guide(page: Page, text: string) {
  await menu(page, /Guide the next reply/);
  await bar(page).getByRole('textbox').fill(text);
}

test('an instruction goes with the next reply once and shows in the inspector', { tag: '@phone' }, async ({ page }) => {
  const id = await open(page);
  const before = (await texts(id)).length;
  await guide(page, 'She refuses to open the gate.');

  // The preview of the next request has it as its own part.
  await menu(page, /See and edit the prompt/);
  const dialog = page.getByRole('dialog');
  const part = dialog.locator('details').filter({ hasText: 'instruction for this reply' });
  await part.locator('summary').click();
  await expect(part).toContainText('She refuses to open the gate.');
  await dialog.getByRole('button', { name: 'Close' }).first().click();

  await message(page).fill('Open up!');
  await page.locator('button.send').click();
  await expect(page.locator('article.msg').getByText(REPLY)).toHaveCount(1);
  await expect(bar(page)).toHaveCount(0);
  expect(prompts()[0]).toContain('She refuses to open the gate.');

  // The next reply is asked for without it, and it is nowhere in the chat.
  await page.locator('button.send').click();
  await expect(page.locator('article.msg').getByText(REPLY)).toHaveCount(2);
  expect(prompts()).toHaveLength(2);
  expect(prompts()[1]).not.toContain('She refuses');
  expect((await texts(id)).slice(before)).toEqual(['Open up!', REPLY, REPLY]);

  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width);
});

test('writing my reply with an instruction fills the message box and sends nothing', { tag: '@phone' }, async ({ page }) => {
  const id = await open(page);
  const before = await texts(id);
  await guide(page, 'I give up and leave.');
  await bar(page).getByRole('button', { name: 'Write my reply for me' }).click();
  await expect(message(page)).toHaveValue(REPLY);
  await expect(bar(page)).toHaveCount(0);
  expect(prompts()).toHaveLength(1);
  expect(prompts()[0]).toContain('I give up and leave.');
  expect(await texts(id)).toEqual(before);
});

test('the instruction survives a reload and can be removed', async ({ page }) => {
  await open(page);
  await guide(page, 'Mention rain.');
  // The draft is written a moment after typing stops.
  await page.waitForTimeout(600);
  await page.reload();
  await expect(bar(page).getByRole('textbox')).toHaveValue('Mention rain.');
  await bar(page).getByRole('button', { name: 'Remove the instruction' }).click();
  await expect(bar(page)).toHaveCount(0);

  await page.locator('button.send').click();
  await expect(page.locator('article.msg').getByText(REPLY)).toHaveCount(1);
  expect(prompts()[0]).not.toContain('Mention rain.');
});

test('/guide and /impersonate take an instruction', async ({ page }) => {
  await open(page);
  await message(page).fill('/guide She laughs.');
  await message(page).press('Enter');
  await expect(page.locator('article.msg').getByText(REPLY)).toHaveCount(1);
  await expect(message(page)).toHaveValue('');
  await message(page).fill('/impersonate I laugh too.');
  await message(page).press('Enter');
  await expect(message(page)).toHaveValue(REPLY);
  expect(prompts()[0]).toContain('She laughs.');
  expect(prompts()[1]).toContain('I laugh too.');
});

test('a draft that finishes before its request is answered replaces the command', async ({ page }) => {
  await open(page);
  // Holds the answer back until the model is long done, as a fast model does.
  await page.route('**/generate', async (route) => {
    const response = await route.fetch();
    await page.waitForTimeout(800);
    await route.fulfill({ response });
  });
  await message(page).fill('/impersonate');
  await message(page).press('Enter');
  await expect(message(page)).toHaveValue(REPLY);
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// Repairing the grammar of replies (AST-09, #985): from a reply's menu and
// for selected messages. The old text stays under "edited". Runs on desktop
// and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

const BROKEN = ['the gate creak and she dont move', 'he wait by teh old wall it rains'];
const FIXED = ['The gate creaks, and she doesn\'t move.', 'He waits by the old wall. It rains.'];
const answer = (text: string) => `<reply>\n${text}\n</reply>`;

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('fix-grammar', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel();
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

test.beforeEach(() => {
  model.requests.length = 0;
  model.setDelay(5);
});

const row = (page: Page, text: string) => page.locator('article.msg').filter({ has: page.getByText(text, { exact: true }) });

/** A chat with two broken replies and a message of ours between them. */
async function open(page: Page): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const op = () => `grammar-${Date.now()}-${Math.random()}`;
  const { chat_id: id } = await env.api.post<any>('/api/chats', { op_id: op(), character_id: character });
  const send = (text: string, more = {}) => env.api.post(`/api/chats/${id}/messages`, { op_id: op(), text, ...more });
  await send(BROKEN[0]!, { send_as: 'character', character_id: character });
  await send('i says nothing');
  await send(BROKEN[1]!, { send_as: 'character', character_id: character });
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  // Newest chat first.
  await page.locator('.list .row').first().click();
  await expect(row(page, BROKEN[1]!)).toBeVisible();
  return id;
}

async function act(page: Page, text: string, name: string) {
  await row(page, text).getByRole('button', { name: 'Message actions' }).click();
  await row(page, text).getByRole('button', { name, exact: true }).click();
}

test('fixes an earlier reply and keeps the old text', { tag: '@phone' }, async ({ page }) => {
  await open(page);
  // Slow enough to see that it is on its way.
  model.setDelay(150);
  model.setReplies([answer(FIXED[0]!)]);
  await act(page, BROKEN[0]!, 'Fix grammar');
  await expect(row(page, BROKEN[0]!)).toContainText('fixing grammar');
  await expect(row(page, FIXED[0]!)).toBeVisible();
  await expect(page.getByText('Grammar fixed in 1 reply.')).toBeVisible();
  await expect(row(page, BROKEN[1]!)).toBeVisible();
  expect(model.requests).toHaveLength(1);
  expect(model.requests[0].prompt).toContain(BROKEN[0]);
  expect(model.requests[0].prompt).not.toContain(BROKEN[1]);

  await row(page, FIXED[0]!).getByRole('button', { name: 'edited', exact: true }).click();
  await page.getByRole('region', { name: 'Earlier versions' }).getByRole('button', { name: 'Restore' }).click();
  await expect(page.locator('article.msg .md').getByText(BROKEN[0]!, { exact: true })).toBeVisible();
});

test('fixes the replies among the selected messages', { tag: '@phone' }, async ({ page }) => {
  const id = await open(page);
  // One repair, and one answer that is another reply.
  model.setReplies([answer(FIXED[0]!), answer('Thunder rolls over some distant hills while wolves howl at an empty sky.')]);
  await act(page, BROKEN[0]!, 'Select messages');
  await row(page, BROKEN[1]!).click();
  const bar = page.getByRole('toolbar', { name: 'Selected messages' });
  await bar.getByRole('button', { name: 'Select range' }).click();
  await expect(bar).toContainText('3 selected');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width);
  await bar.getByRole('button', { name: 'Fix grammar' }).click();
  await expect(bar).toHaveCount(0);

  await expect(row(page, FIXED[0]!)).toBeVisible();
  await expect(page.getByText(/Grammar fixed in 1 reply\..*changed too many words/)).toBeVisible();
  const texts = ((await env.api.get<any>(`/api/chats/${id}`)).messages as any[]).map((m) => m.parts[0].content);
  expect(texts.slice(1)).toEqual([FIXED[0], 'i says nothing', BROKEN[1]]);
  expect(model.requests).toHaveLength(2);
});

test('only your own messages selected leaves nothing to fix', { tag: '@phone' }, async ({ page }) => {
  await open(page);
  await act(page, 'i says nothing', 'Select messages');
  await expect(page.getByRole('toolbar', { name: 'Selected messages' }).getByRole('button', { name: 'Fix grammar' })).toBeDisabled();
});

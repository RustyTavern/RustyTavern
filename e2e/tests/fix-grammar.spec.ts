// SPDX-License-Identifier: AGPL-3.0-or-later

// Repairing the grammar of replies (AST-09, #985): from a reply's menu and
// for selected messages. The old text stays under "edited". Runs on desktop
// and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { openFold, openSettings } from '../lib/settings.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

const BROKEN = ['the gate creak and she dont move', 'he wait by teh old wall it rains'];
const FIXED = ['The gate creaks, and she doesn\'t move.', 'He waits by the old wall. It rains.'];
const REWRITE = 'Thunder rolls over some distant hills while wolves howl at an empty sky.';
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
  await expect(page.getByText('Grammar fixed in 1 message.')).toBeVisible();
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
  model.setReplies([answer(FIXED[0]!), answer(REWRITE)]);
  await act(page, BROKEN[0]!, 'Select messages');
  await row(page, BROKEN[1]!).click();
  const bar = page.getByRole('toolbar', { name: 'Selected messages' });
  await bar.getByRole('button', { name: 'Select range' }).click();
  await expect(bar).toContainText('3 selected');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width);
  await bar.getByRole('button', { name: 'Fix grammar' }).click();
  await expect(bar).toHaveCount(0);

  await expect(row(page, FIXED[0]!)).toBeVisible();
  await expect(page.getByText(/Grammar fixed in 1 message\..*1 fix changed too much/)).toBeVisible();
  await expect(row(page, BROKEN[1]!).getByRole('button', { name: 'review fix' })).toBeVisible();
  const texts = ((await env.api.get<any>(`/api/chats/${id}`)).messages as any[]).map((m) => m.parts[0].content);
  expect(texts.slice(1)).toEqual([FIXED[0], 'i says nothing', BROKEN[1]]);
  expect(model.requests).toHaveLength(2);
});

test('only your own messages selected leaves nothing to fix', { tag: '@phone' }, async ({ page }) => {
  await open(page);
  await act(page, 'i says nothing', 'Select messages');
  await expect(page.getByRole('toolbar', { name: 'Selected messages' }).getByRole('button', { name: 'Fix grammar' })).toBeDisabled();
});

/** Asks for a fix that changes too much, and opens it. */
async function review(page: Page) {
  model.setReplies([answer(REWRITE)]);
  await act(page, BROKEN[0]!, 'Fix grammar');
  await expect(page.getByText(/^1 fix changed too much/)).toBeVisible();
  // It is kept on the server.
  await page.reload();
  await row(page, BROKEN[0]!).getByRole('button', { name: 'review fix' }).click();
  const panel = page.getByRole('region', { name: 'Grammar fix to review' });
  await expect(panel).toContainText('too many words');
  await expect(panel.locator('del').first()).toContainText('the gate');
  await expect(panel.locator('ins').first()).toContainText('Thunder');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width);
  return panel;
}

test('a fix that changes too much is saved once accepted', { tag: '@phone' }, async ({ page }) => {
  await open(page);
  const panel = await review(page);
  // With the keyboard.
  await panel.getByRole('button', { name: 'Accept fix' }).focus();
  await page.keyboard.press('Enter');
  await expect(row(page, REWRITE)).toBeVisible();
  await expect(panel).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'review fix' })).toHaveCount(0);
  await row(page, REWRITE).getByRole('button', { name: 'edited', exact: true }).click();
  await expect(page.getByRole('region', { name: 'Earlier versions' })).toContainText(BROKEN[0]!);
});

test('a rejected fix changes nothing, on every screen', { tag: '@phone' }, async ({ page, context }) => {
  const id = await open(page);
  const panel = await review(page);
  const other = await context.newPage();
  await other.goto(`${env.server.url}/#/chat/${id}`);
  await expect(row(other, BROKEN[0]!).getByRole('button', { name: 'review fix' })).toBeVisible();
  await panel.getByRole('button', { name: 'Reject fix' }).click();
  await expect(page.getByText('Fix rejected.')).toBeVisible();
  for (const p of [page, other]) {
    await expect(p.getByRole('button', { name: 'review fix' })).toHaveCount(0);
    await expect(row(p, BROKEN[0]!)).toBeVisible();
  }
  const texts = ((await env.api.get<any>(`/api/chats/${id}`)).messages as any[]).map((m) => m.parts[0].content);
  expect(texts.slice(1)).toEqual([BROKEN[0], 'i says nothing', BROKEN[1]]);
});

async function type(page: Page, text: string) {
  await page.getByRole('textbox', { name: 'Message' }).fill(text);
  await page.getByRole('button', { name: 'Run', exact: true }).click();
}

const messages = async (id: number) => ((await env.api.get<any>(`/api/chats/${id}`)).messages as any[]).map((m) => m.parts[0].content);
/** The greeting is message 1, so the three after it are 2 to 4. */
const RANGE = '2-4';

test('a command fixes a range, and my own messages only when told', { tag: '@phone' }, async ({ page }) => {
  const id = await open(page);
  await expect(row(page, BROKEN[1]!).getByText('#4', { exact: true })).toBeVisible();
  model.setReplies([answer(FIXED[0]!), answer(FIXED[1]!)]);
  await type(page, `/fix-grammar ${RANGE}`);
  await expect(page.getByText('Grammar fixed in 2 messages.')).toBeVisible();
  expect((await messages(id)).slice(1)).toEqual([FIXED[0], 'i says nothing', FIXED[1]]);
  expect(model.requests).toHaveLength(2);

  model.setReplies([answer('I say nothing.')]);
  await type(page, '/fix-grammar 3 user');
  await expect(row(page, 'I say nothing.')).toBeVisible();
  expect(model.requests).toHaveLength(3);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width);
});

test('a bad range runs nothing and says why', { tag: '@phone' }, async ({ page }) => {
  await open(page);
  for (const [range, why] of [
    ['4-2', /does not understand "4-2"/],
    ['some', /does not understand "some"/],
    ['2-9999', /There is no message 9999 in this chat\. The last one is 4\./],
    ['3', /There is nothing to fix there/],
  ] as const) {
    await type(page, `/fix-grammar ${range}`);
    await expect(page.getByText(why)).toBeVisible();
  }
  expect(model.requests).toHaveLength(0);
});

test('one stop ends all of them', { tag: '@phone' }, async ({ page }) => {
  const id = await open(page);
  model.setDelay(400);
  model.setReplies([answer(FIXED[0]!), answer(FIXED[1]!)]);
  await type(page, `/fix-grammar ${RANGE}`);
  const progress = page.getByTestId('grammar-progress');
  await expect(progress).toContainText('2 messages left');
  await progress.getByRole('button', { name: 'Stop fixing' }).click();
  await expect(progress).toHaveCount(0);
  await expect(page.getByText('fixing grammar', { exact: true })).toHaveCount(0);
  expect((await messages(id)).slice(1)).toEqual([BROKEN[0], 'i says nothing', BROKEN[1]]);
  expect(await env.api.get<any>('/api/generations')).toEqual([]);
});

test('the limit decides which fixes ask', { tag: '@phone' }, async ({ page }) => {
  const id = await open(page);
  await openSettings(page, 'Reply settings');
  await openFold(page, 'Limits');
  const limit = page.locator('[data-setting="grammar_limit"]');
  await limit.getByRole('spinbutton').fill('100');
  await limit.getByRole('spinbutton').press('Tab');
  await expect(limit).toContainText('Changed by you');
  await expect.poll(async () => (await env.api.get<any>('/api/settings?scope=user')).entries.grammar_limit?.value).toBe(100);
  // A change of the hash alone does not load the page again.
  await page.goto('about:blank');
  await page.goto(`${env.server.url}/#/chat/${id}`);
  await expect(row(page, BROKEN[1]!)).toBeVisible();
  model.setReplies([answer(REWRITE), answer(FIXED[1]!)]);
  await type(page, `/fix-grammar ${RANGE}`);
  await expect(page.getByText('Grammar fixed in 2 messages.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'review fix' })).toHaveCount(0);
  expect((await messages(id)).slice(1)).toEqual([REWRITE, 'i says nothing', FIXED[1]]);

  // With the built-in limit such a fix asks.
  await env.api.setUserSetting('grammar_limit', null);
  model.setReplies([answer(BROKEN[0]!)]);
  await type(page, '/fix-grammar 2');
  await expect(row(page, REWRITE).getByRole('button', { name: 'review fix' })).toBeVisible();
});

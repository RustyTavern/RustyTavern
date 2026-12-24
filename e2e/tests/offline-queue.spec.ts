// SPDX-License-Identifier: AGPL-3.0-or-later

// Messages typed while the server cannot be reached (#55): they wait on the
// device, over a reload, and go out once, in order, when it is back.
// Runs at desktop width and on a phone (playwright.config.ts).

import { expect, type Page, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch, startServer } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('offline-queue', { cards: 5, chats: 5, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Good to have you back.', delayMs: 5 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

const box = (page: Page) => page.getByRole('textbox', { name: 'Message', exact: true });
const waiting = (page: Page) => page.locator('.unsent[data-op]');

async function openChat(page: Page, name: string): Promise<number> {
  const chats = await env.api.get<any[]>('/api/chats');
  const id = chats.find((c) => c.members.includes(name)).id;
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: name }).first().click();
  await expect(box(page)).toBeVisible();
  // The box shows before the messages do, and a server stopped in between
  // leaves the chat loading, without the list the waiting messages are in.
  await expect(page.locator('article.msg').first()).toBeVisible();
  return id;
}

async function say(page: Page, text: string) {
  await box(page).fill(text);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
}

/** What the user said in the chat, oldest first, as the server has it. */
async function said(id: number, among: string[]): Promise<string[]> {
  const chat = await env.api.get<any>(`/api/chats/${id}`);
  const texts = chat.messages.map((m: any) => m.parts.map((p: any) => p.content).join(''));
  return texts.filter((t: string) => among.includes(t));
}

test('messages typed offline wait, can be changed, and go out in order after newer ones', { tag: '@phone' }, async ({ page, context }) => {
  const id = await openChat(page, 'Seed 000');
  const asked = model.requests.length;
  await context.setOffline(true);
  await say(page, 'First from the train.');
  await say(page, 'Second, with a tpyo.');
  await say(page, 'Third, never mind.');
  await expect(waiting(page)).toHaveCount(3);
  await expect(waiting(page).first()).toContainText('Waiting to send');

  await waiting(page).nth(1).getByRole('button', { name: 'Edit' }).click();
  await page.getByRole('textbox', { name: 'Edit unsent message' }).fill('Second, with a typo.');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(waiting(page).nth(1)).toContainText('Second, with a typo.');
  await waiting(page).nth(2).getByRole('button', { name: 'Remove' }).click();
  await expect(waiting(page)).toHaveCount(2);

  // Another device writes in the same chat meanwhile.
  await env.api.post(`/api/chats/${id}/messages`, { text: 'Written on the desktop.' });

  await context.setOffline(false);
  await expect(waiting(page)).toHaveCount(0, { timeout: 40_000 });
  const mine = ['Written on the desktop.', 'First from the train.', 'Second, with a typo.'];
  for (const t of mine) await expect(page.getByText(t, { exact: true })).toHaveCount(1);
  expect(await said(id, [...mine, 'Second, with a tpyo.', 'Third, never mind.'])).toEqual(mine);
  // The two that waited get one reply, after both.
  await expect(page.getByText('Good to have you back.', { exact: true })).toHaveCount(1);
  expect(model.requests.length).toBe(asked + 1);
  expect(String(model.requests.at(-1).prompt)).toContain('Second, with a typo.');
});

test('waiting messages survive a reload with the server down', { tag: '@phone' }, async ({ page }) => {
  const id = await openChat(page, 'Seed 001');
  // The app's own files are cached once its service worker is in place.
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => undefined));
  const { port, dataDir } = env.server;
  await env.server.stop();
  await say(page, 'Is anyone there?');
  await expect(waiting(page)).toContainText('Waiting to send');

  await page.reload();
  await expect(page.getByText('Could not reach the RustyTavern server.')).toBeVisible();
  await expect(waiting(page)).toContainText('Is anyone there?');
  await expect(waiting(page)).toContainText('Waiting to send');

  env.server = await startServer({ dataDir, port });
  await expect(waiting(page)).toHaveCount(0, { timeout: 40_000 });
  await expect.poll(() => said(id, ['Is anyone there?', 'Good to have you back.'])).toEqual(['Is anyone there?', 'Good to have you back.']);
});

test('a message the server refuses is kept with the reason and can be sent later', { tag: '@phone' }, async ({ page, context }) => {
  const id = await openChat(page, 'Seed 002');
  await context.setOffline(true);
  await say(page, 'Do not lose this.');
  await expect(waiting(page)).toContainText('Waiting to send');
  const { rev } = await env.api.get<any>(`/api/chats/${id}`);
  await env.api.post('/api/trash/delete', { kind: 'chat', id, base_rev: rev });
  await context.setOffline(false);

  await page.getByRole('button', { name: 'Show', exact: true }).click({ timeout: 40_000 });
  const dialog = page.getByRole('dialog', { name: 'Not sent yet' });
  await expect(dialog).toContainText('Do not lose this.');
  await expect(dialog).toContainText('This chat is in the trash');

  // Kept over a reload, and reachable from the count under the chat list.
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: 'Chats', exact: true });
  if (await chats.isVisible()) await chats.click();
  await page.getByRole('button', { name: '1 unsent' }).click();
  await expect(dialog).toContainText('Do not lose this.');

  await env.api.post('/api/trash/restore', { kind: 'chat', id });
  await dialog.getByRole('button', { name: 'Try again' }).click();
  await expect(dialog).toContainText('Everything is sent.');
  expect(await said(id, ['Do not lose this.'])).toEqual(['Do not lose this.']);
});

test('an answer lost on the way does not store the message twice', { tag: '@phone' }, async ({ page }) => {
  const id = await openChat(page, 'Seed 003');
  let lost = 0;
  await page.route('**/api/chats/*/messages', async (route) => {
    if (lost++ > 0) return route.fallback();
    await route.fetch();
    await route.abort('connectionreset');
  });
  await say(page, 'Only once, please.');
  await expect.poll(() => lost).toBe(2);
  await expect(waiting(page)).toHaveCount(0);
  await expect(page.getByText('Only once, please.', { exact: true })).toHaveCount(1);
  expect(await said(id, ['Only once, please.'])).toEqual(['Only once, please.']);
});

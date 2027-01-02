// SPDX-License-Identifier: AGPL-3.0-or-later

// A summary stays up to date when a covered reply is regenerated, that fails
// before any text, and the empty alternate goes again (#1077).

import { expect, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch, until } from '../lib/server.ts';
import { startFakeModel } from '../fake-model.mjs';

const REPLY = 'The gate opens slowly.';

let env: Env;

scenario.beforeAll(async () => {
  env = await seededServer('summary-empty-alternate', { cards: 1, chats: 0, quickReplies: false });
});

scenario.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function connect(url: string) {
  const conn = await env.api.addConnection(url);
  await env.api.setUserSetting('connection', conn.id ?? conn.connection?.id);
}

/** A chat whose summary covers a reply, which shows an empty alternate after a failed regenerate. */
async function failedRegenerate(): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const { chat_id: chat } = await env.api.post<any>('/api/chats', { character_id: character });
  await env.api.post(`/api/chats/${chat}/messages`, { text: 'Which gate?' });
  const last = async () => (await env.api.get<any>(`/api/chats/${chat}`)).messages.at(-1);
  const model = await startFakeModel({ kind: 'kobold', reply: REPLY, delayMs: 1 });
  await connect(model.url);
  await env.api.post(`/api/chats/${chat}/generate`, { kind: 'new' });
  const reply = await until('the reply', async () => {
    const m = await last();
    return m.status === 'complete' && m.parts.some((p: any) => p.content === REPLY) && m;
  });
  await env.api.post(`/api/chats/${chat}/summary`, { base_rev: 0, content: 'They found the gate.', last_message_id: reply.id });

  await model.close();
  await env.api.post(`/api/chats/${chat}/generate`, { kind: 'swipe' });
  await until('the regenerate to fail', async () => (await last()).status === 'error', 60_000);
  expect((await last()).active_swipe).toBe(1);
  return chat;
}

async function openChat(page: Page) {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await page.locator('.list .row').first().click();
  await expect(page.locator('article.msg').last().locator('.swipes .count')).toHaveText('2/2');
}

async function notMarked(page: Page, chat: number) {
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  const panel = page.getByRole('dialog', { name: 'Chat summary' });
  await expect(panel.getByRole('textbox', { name: 'Summary text' })).toHaveValue('They found the gate.');
  await expect(panel.getByTestId('summary-stale')).toHaveCount(0);
  expect((await env.api.get<any>(`/api/chats/${chat}/summary`)).summary.stale).toBe(false);
}

scenario('removing the empty alternate of a failed regenerate leaves the summary up to date', async ({ page }) => {
  const reply = page.locator('article.msg').last();
  const chat = await Given('a summarized reply that shows the empty alternate of a failed regenerate', async () => {
    const id = await failedRegenerate();
    await openChat(page);
    return id;
  });

  await When('the empty alternate is removed', async () => {
    await reply.locator('.swipes .count').click();
    const items = reply.getByRole('region', { name: 'Alternate replies' }).locator('ol li');
    await items.nth(1).getByRole('button', { name: 'Remove' }).click();
  });

  await Then('the reply is shown again', () => expect(reply).toContainText(REPLY));
  await And('the summary is not marked out of date', () => notMarked(page, chat));
});

scenario('going back to the reply after a failed regenerate leaves the summary up to date', { tag: '@phone' }, async ({ page }) => {
  const reply = page.locator('article.msg').last();
  const chat = await Given('a summarized reply that shows the empty alternate of a failed regenerate', async () => {
    const id = await failedRegenerate();
    await openChat(page);
    return id;
  });

  await When('the previous alternate is shown', () => reply.getByRole('button', { name: 'Previous alternate reply' }).click());

  await Then('the reply is shown again', () => expect(reply).toContainText(REPLY));
  await And('the summary is not marked out of date', () => notMarked(page, chat));
});

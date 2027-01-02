// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #753: a one-to-one chat starts from the chat list, not only through
// Characters. Runs on desktop and phone.

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('new-chat-from-list', { cards: 2, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function clearChats() {
  const now = await env.api.get<any>('/api/chats/index');
  if (now.chats.length) await env.api.post('/api/chats/trash', { chats: now.chats.map((c: any) => ({ id: c.id, base_rev: c.rev })) });
}

async function openList(page: Page) {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  await expect(page.getByRole('searchbox', { name: 'Search chats' })).toBeVisible();
}

scenario('the plus button offers a new chat and a new group chat', { tag: '@phone' }, async ({ page }) => {
  await Given('the chat list is open', async () => {
    await clearChats();
    await openList(page);
  });
  await When('the plus button is pressed', () => page.getByRole('button', { name: 'New chat or group' }).click());
  await Then('it offers New chat and New group chat', async () => {
    await expect(page.getByRole('menuitem', { name: 'New chat', exact: true })).toBeVisible();
    await expect(page.getByRole('menuitem', { name: 'New group chat' })).toBeVisible();
  });
});

scenario('New chat picks a character, starts the chat and opens it', { tag: '@phone' }, async ({ page }) => {
  const name = await Given('the chat list is open and a character exists', async () => {
    await clearChats();
    await openList(page);
    return (await env.api.get<any>('/api/characters')).characters[0].name as string;
  });
  await When('New chat is chosen and a character picked', async () => {
    await page.getByRole('button', { name: 'New chat or group' }).click();
    await page.getByRole('menuitem', { name: 'New chat', exact: true }).click();
    await page.getByRole('option', { name }).click();
  });
  await Then('the chat exists with that character and is open', async () => {
    await expect.poll(async () => (await env.api.get<any>('/api/chats/index')).chats.length).toBe(1);
    const index = await env.api.get<any>('/api/chats/index');
    expect(index.chats[0].member_ids.map((id: number) => index.names[id])).toEqual([name]);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(page.getByRole('textbox', { name: /message/i })).toBeVisible();
  });
  await And('the list shows it', async () => {
    if (await page.getByRole('button', { name: /^Chats/ }).isVisible()) await page.getByRole('button', { name: /^Chats/ }).click();
    await expect(page.locator('aside .list .row')).toHaveCount(1);
  });
});

scenario('the empty chat list offers the same action', { tag: '@phone' }, async ({ page }) => {
  await Given('no chats exist', async () => {
    await clearChats();
    await openList(page);
  });
  await When('the empty list is shown', () => expect(page.locator('aside .list').getByRole('button', { name: 'New chat', exact: true })).toBeVisible());
  await Then('it has New chat, which starts a chat', async () => {
    await page.locator('aside .list').getByRole('button', { name: 'New chat', exact: true }).click();
    await expect(page.getByRole('dialog', { name: 'New chat' })).toBeVisible();
  });
});

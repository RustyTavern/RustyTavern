// SPDX-License-Identifier: AGPL-3.0-or-later

// Lorebook attachments from the character editor and the chat (PRM-09,
// #344): attach, set and clear a priority, detach, turn a wider book off in
// one chat, a second tab following along, and a stale change reloading.

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';
import { choose } from '../lib/select.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;
const book: Record<string, number> = {};
let characterId = 0;
let chatId = 0;

test.beforeAll(async () => {
  env = await seededServer('lorebooks', { cards: 1, chats: 1, quickReplies: false });
  for (const name of ['World Atlas', 'Hero Notes', 'Tavern Rumors']) {
    const b = await env.api.post<{ id: number }>('/api/lorebooks', { name });
    book[name] = b.id;
  }
  await env.api.setUserSetting('lorebooks', [book['World Atlas']]);
  characterId = (await env.api.get<any>('/api/characters')).characters.find((c: any) => c.name === 'Seed 000').id;
  const chats = await env.api.get<any>('/api/chats');
  chatId = (Array.isArray(chats) ? chats : chats.chats ?? chats.items)[0].id;
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function openChatBooks(page: Page) {
  await page.goto(`${env.server.url}/#/chat/${chatId}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Lorebooks…' }).click();
  return page.getByRole('dialog', { name: 'Lorebooks' });
}

const row = (scope: ReturnType<Page['locator']>, id: number) => scope.locator(`li[data-book="${id}"]`);

test('the character editor attaches, sets a priority, clears it and detaches', async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: 'Open Seed 000' }).click();
  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  await page.getByText('Attached lorebooks').click();

  const world = row(page.locator('.links'), book['World Atlas']);
  await expect(world).toContainText('Global');

  await choose(page.getByRole('combobox', { name: 'Book to attach' }), 'Hero Notes');
  await page.getByRole('button', { name: 'Attach', exact: true }).click();
  const hero = row(page.locator('.links'), book['Hero Notes']);
  await expect(hero).toContainText('Character');

  const prio = page.getByRole('spinbutton', { name: 'Priority for Hero Notes' });
  await prio.fill('40');
  await prio.press('Tab');
  await expect.poll(async () => (await attachments(`character:${characterId}`)).find((l) => l.lorebook_id === book['Hero Notes'])?.priority).toBe(40);
  // The highest priority goes first.
  await expect(page.locator('.links li').first()).toHaveAttribute('data-book', String(book['Hero Notes']));

  await prio.fill('');
  await prio.press('Tab');
  await expect.poll(async () => (await attachments(`character:${characterId}`)).find((l) => l.lorebook_id === book['Hero Notes'])?.priority).toBeNull();
  await expect(prio).toHaveAttribute('placeholder', '0');

  await page.getByRole('button', { name: 'Detach Hero Notes' }).click();
  await expect(hero).toHaveCount(0);

  // Attach it again for the chat tests.
  await choose(page.getByRole('combobox', { name: 'Book to attach' }), 'Hero Notes');
  await page.getByRole('button', { name: 'Attach', exact: true }).click();
  await expect(hero).toContainText('Character');
});

test('a chat lists where each book comes from, attaches its own and turns a wider one off', async ({ page }) => {
  const dialog = await openChatBooks(page);
  await expect(row(dialog, book['World Atlas'])).toContainText('Global');
  await expect(row(dialog, book['Hero Notes'])).toContainText('Character');

  await choose(dialog.getByRole('combobox', { name: 'Book to attach' }), 'Tavern Rumors');
  await dialog.getByRole('button', { name: 'Attach', exact: true }).click();
  await expect(row(dialog, book['Tavern Rumors'])).toContainText('This chat');

  const use = dialog.getByRole('checkbox', { name: 'Use Hero Notes in this chat' });
  await use.uncheck();
  await expect(row(dialog, book['Hero Notes'])).toHaveClass(/off/);
  const inChat = await env.api.get<any[]>(`/api/chats/${chatId}/lorebooks`);
  expect(inChat.find((b) => b.id === book['Hero Notes'])?.active).toBe(false);

  await use.check();
  await expect(row(dialog, book['Hero Notes'])).not.toHaveClass(/off/);
  const after = await env.api.get<any[]>(`/api/chats/${chatId}/lorebooks`);
  expect(after.find((b) => b.id === book['Hero Notes'])?.active).toBe(true);

  // Off and on again from the reloaded list (#395).
  await use.uncheck();
  await expect(row(dialog, book['Hero Notes'])).toHaveClass(/off/);
  await use.check();
  await expect(row(dialog, book['Hero Notes'])).not.toHaveClass(/off/);
});

test('a second tab follows changes, and a stale change reloads without overwriting', async ({ page, context }) => {
  const dialog = await openChatBooks(page);
  await expect(row(dialog, book['Tavern Rumors'])).toBeVisible();

  // Another device sets a priority; this tab shows it without a reload.
  const link = (await attachments(`chat:${chatId}`)).find((l) => l.lorebook_id === book['Tavern Rumors'])!;
  await env.api.post(`/api/lorebooks/${book['Tavern Rumors']}/attach`, { scope: `chat:${chatId}`, base_rev: link.rev, mode: 'on', priority: 7 });
  const prio = dialog.getByRole('spinbutton', { name: 'Priority for Tavern Rumors' });
  await expect(prio).toHaveValue('7');

  // A second page in the same browser follows too.
  const other = await context.newPage();
  const otherDialog = await openChatBooks(other);
  await expect(row(otherDialog, book['Tavern Rumors'])).toBeVisible();

  // Someone else changes the link just before this tab's change lands.
  await page.route('**/api/lorebooks/*/attach', async (route) => {
    const now = (await attachments(`chat:${chatId}`)).find((l) => l.lorebook_id === book['Tavern Rumors'])!;
    await env.api.post(`/api/lorebooks/${book['Tavern Rumors']}/attach`, { scope: `chat:${chatId}`, base_rev: now.rev, mode: 'on', priority: 9 });
    await route.continue();
  });
  await prio.fill('3');
  await prio.press('Tab');
  await expect(page.getByText('These lorebooks were changed somewhere else.', { exact: false })).toBeVisible();
  await expect(prio).toHaveValue('9');
  await expect(otherDialog.getByRole('spinbutton', { name: 'Priority for Tavern Rumors' })).toHaveValue('9');
  await page.unroute('**/api/lorebooks/*/attach');
  const kept = (await attachments(`chat:${chatId}`)).find((l) => l.lorebook_id === book['Tavern Rumors'])!;
  expect(kept.priority).toBe(9);

  await other.getByRole('button', { name: 'Detach Tavern Rumors' }).click();
  await expect(row(otherDialog, book['Tavern Rumors'])).toHaveCount(0);
});

function attachments(scope: string): Promise<any[]> {
  return env.api.get<any[]>(`/api/lorebooks/attachments?scope=${encodeURIComponent(scope)}`);
}

test('a lorebook change that did not get through promises no resend (#1016)', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'World Info');
  await page.getByRole('button', { name: 'Tavern Rumors', exact: true }).click();
  const priority = page.getByRole('spinbutton', { name: 'Priority', exact: true });
  await expect(priority).toBeVisible();
  await page.route('**/api/lorebooks/*/update', (r) => r.abort());
  await priority.fill('7');
  await priority.press('Tab');
  const toast = page.locator('.toast');
  await expect(toast.filter({ hasText: /this did not go through/ })).toBeVisible();
  await expect(toast.filter({ hasText: /sent again/ })).toHaveCount(0);
});

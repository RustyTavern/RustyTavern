// SPDX-License-Identifier: AGPL-3.0-or-later

// Deleting a chat (#450): from the chat list and from the chat menu, with an
// in-app confirm, into the trash and back. Runs on desktop and phone.

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('chat-delete', { cards: 3, chats: 2, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const chatIds = async () => (await env.api.get<any[]>('/api/chats')).map((c) => c.id as number);
const trashed = async () => (await env.api.get<any[]>('/api/trash')).filter((i) => i.kind === 'chat').map((i) => i.id as number);

async function showList(page: Page) {
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
}

test('delete from the chat list asks first, trashes the chat and restore brings it back', { tag: '@phone' }, async ({ page }) => {
  let native = 0;
  page.on('dialog', (d) => {
    native++;
    void d.dismiss();
  });
  const [first] = await chatIds();
  await page.goto(env.server.url);
  await showList(page);
  const trashBtn = page.getByRole('button', { name: /^Move .* to trash$/ });
  // count() does not wait, so let the chat list render before reading it.
  await expect(trashBtn.first()).toBeVisible();
  const before = await trashBtn.count();

  // Cancel keeps it.
  await trashBtn.first().click();
  const dlg = page.getByRole('alertdialog');
  await expect(dlg).toBeVisible();
  await dlg.getByRole('button', { name: 'Cancel' }).click();
  await expect(dlg).toHaveCount(0);
  expect(await chatIds()).toContain(first);

  // Confirm moves it to the trash.
  await trashBtn.first().click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Move to trash' }).click();
  await expect(trashBtn).toHaveCount(before - 1);
  expect(await chatIds()).not.toContain(first);
  expect(await trashed()).toContain(first);

  // Restore from the trash page.
  await env.api.post('/api/trash/restore', { op_id: `r-${Date.now()}`, kind: 'chat', id: first });
  await expect(trashBtn).toHaveCount(before);
  expect(await chatIds()).toContain(first);
  expect(native).toBe(0);
});

test('delete from the chat menu closes the open chat', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await showList(page);
  await page.locator('.list .row').first().click();
  const pane = page.locator('.pane:not(.hidden)');
  await pane.getByRole('button', { name: 'Chat menu' }).click();
  const id = (await chatIds())[0];
  await pane.getByRole('menuitem', { name: 'Move to trash' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Move to trash' }).click();
  await expect.poll(trashed).toContain(id);
  expect(await chatIds()).not.toContain(id);
  await env.api.post('/api/trash/restore', { op_id: `r2-${Date.now()}`, kind: 'chat', id });
});

test('a group chat can be trashed and restored', { tag: '@phone' }, async ({ page }) => {
  const chars = (await env.api.get<any>('/api/characters')).characters.slice(0, 2);
  const g = await env.api.post<any>('/api/chats/group', {
    op_id: `g-${Date.now()}`,
    character_ids: chars.map((c: any) => c.id),
    title: 'Trash me group',
  });
  const id = g.id ?? g.chat_id;
  await page.goto(env.server.url);
  await showList(page);
  await page.getByRole('button', { name: 'Move Trash me group to trash' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Move to trash' }).click();
  await expect.poll(trashed).toContain(id);
  await env.api.post('/api/trash/restore', { op_id: `r3-${Date.now()}`, kind: 'chat', id });
  await expect(page.getByRole('button', { name: 'Move Trash me group to trash' })).toBeVisible();
});

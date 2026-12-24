// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #702: {{user}} and {{char}} in a message show the persona's and the
// character's name, and follow a persona that is renamed or switched.

import { expect, type Page, test } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cardPng } from '../lib/seed.ts';
import { cleanScratch } from '../lib/server.ts';

const STORED = 'Hi {{user}}, I am {{Char}}. <USER> nods.';
let env: Env;
let chat: number;
let rin: { id: number; rev: number };

test.beforeAll(async () => {
  env = await seededServer('name-variables', { cards: 0, chats: 0, quickReplies: false });
  const png = cardPng({ name: 'Ann', imageSeed: 1, firstMessage: STORED });
  await env.api.call('POST', `/api/characters/import?filename=Ann.png&op_id=${opId()}`, png);
  const ann = (await env.api.get<any>('/api/characters')).characters[0].id;
  rin = await env.api.post('/api/personas', { name: 'Rin', description: '', is_default: true });
  await env.api.post('/api/personas', { name: 'Kit', description: '' });
  chat = (await env.api.post('/api/chats', { character_id: ann, title: 'Names' })).chat_id;
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

async function openChat(page: Page) {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Names' }).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

test('a greeting shows the names and follows the persona on every device', async ({ page, browser }) => {
  const ctx = await browser.newContext();
  const other = await ctx.newPage();
  const greeting = (p: Page) => p.locator('article.msg').first();
  for (const p of [page, other]) {
    await openChat(p);
    await expect(greeting(p)).toContainText('Hi Rin, I am Ann. Rin nods.');
  }

  // Renamed elsewhere, then switched for this chat only.
  // The chat list shows the names too (#703).
  const row = page.locator('.list .row').filter({ hasText: 'Names' });
  await expect(row).toContainText('Hi Rin, I am Ann.');
  await env.api.post(`/api/personas/${rin.id}/update`, { base_rev: rin.rev, name: 'Robin' });
  for (const p of [page, other]) await expect(greeting(p)).toContainText('Hi Robin, I am Ann.');
  await expect(row).toContainText('Hi Robin, I am Ann.');
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('/persona Kit');
  await box.press('ControlOrMeta+Enter');
  for (const p of [page, other]) await expect(greeting(p)).toContainText('Hi Kit, I am Ann.');

  // What is stored keeps the variables, so the editor shows them.
  const view = await env.api.get<any>(`/api/chats/${chat}`);
  expect(view.messages[0].parts[0].content).toBe(STORED);
  await greeting(page).getByRole('button', { name: 'Message actions' }).click();
  await greeting(page).getByRole('button', { name: 'Edit', exact: true }).click();
  await expect(greeting(page).getByRole('textbox')).toHaveValue(STORED);
  await ctx.close();
});

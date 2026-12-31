// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #1155: the user picks who hears a message in a group. The chat shows
// it, and the prompt of a member who did not hear it only says that something
// was whispered.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('whisper', { cards: 2, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Aye.', delayMs: 5 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

test('a private message reaches only the members picked', async ({ page }) => {
  const chars = (await env.api.get<any>('/api/characters')).characters as any[];
  const [a, b] = chars.map((x) => x.id);
  const chatId = (await env.api.post('/api/chats/group', { character_ids: [a, b] })).chat_id;
  const chat = () => env.api.get<any>(`/api/chats/${chatId}`);
  const name = async (id: number) => (await chat()).members.find((m: any) => m.character_id === id).name;
  const [hears, misses] = [await name(a), await name(b)];
  // Only the one who hears it can be picked for the reply.
  await env.api.post(`/api/chats/${chatId}/members/update`, { character_id: b, muted: true, base_rev: (await chat()).rev });
  const prompt = async (target: number) => (await env.api.post<any>(`/api/chats/${chatId}/prompt`, { kind: 'new', target })).prompt as string;

  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: (await chat()).title }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await page.getByRole('button', { name: 'Everyone hears this' }).click();
  const picker = page.getByRole('group', { name: 'Heard by' });
  await picker.getByRole('button', { name: hears, exact: true }).click();
  await expect(page.locator('.speakers').getByRole('button', { name: `Only ${hears} hears this` })).toBeVisible();
  await box.fill('The locket opens the crypt.');
  await page.getByRole('button', { name: 'Send', exact: true }).click();

  // The message and the reply to it, which could repeat the words.
  const tags = page.locator('article').getByRole('button', { name: `Only ${hears} hears this` });
  await expect(tags).toHaveCount(2);
  await expect.poll(async () => (await chat()).messages.at(-1).status).toBe('complete');
  expect((await chat()).messages.slice(-2).map((m: any) => m.heard_by)).toEqual([[a], [a]]);
  expect(await prompt(a)).toContain('opens the crypt');
  const theirs = await prompt(b);
  expect(theirs).not.toContain('opens the crypt');
  expect(theirs).toContain(`whispers something to ${hears}.*`);

  // The next message is for everyone again.
  await expect(page.getByRole('button', { name: 'Everyone hears this' })).toBeVisible();
  await box.fill('Good night all.');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await expect.poll(async () => (await chat()).messages.length).toBeGreaterThan(5);
  await expect(tags).toHaveCount(2);
  expect(await prompt(b)).toContain('Good night all.');

  // The user tells the other one after all.
  const secret = page.locator('article').filter({ hasText: 'The locket opens the crypt.' });
  await secret.getByRole('button', { name: `Only ${hears} hears this` }).click();
  await secret.getByRole('group', { name: 'Heard by' }).getByRole('button', { name: misses, exact: true }).click();
  await secret.getByRole('button', { name: 'Save' }).click();
  await expect(tags).toHaveCount(1);
  expect(await prompt(b)).toContain('opens the crypt');

  // And takes a public one back from them, from the menu.
  const open = page.locator('article').filter({ hasText: 'Good night all.' });
  await open.getByRole('button', { name: 'Message actions' }).click();
  await open.getByRole('button', { name: 'Who hears this' }).click();
  await open.getByRole('group', { name: 'Heard by' }).getByRole('button', { name: hears, exact: true }).click();
  await open.getByRole('button', { name: 'Save' }).click();
  await expect(tags).toHaveCount(2);
  expect(await prompt(b)).not.toContain('Good night all.');
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// Phone layout regressions from the owner's checkpoint run: the chat's
// lorebook dialog stays inside the screen (#434), the card library's tag row
// is capped and expands on tap (#435), and alternate greetings are as wide as
// the other fields (#436). Runs on the phone project (390 px).

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { chooseIndex } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;
let chatId = 0;

test.beforeAll(async () => {
  env = await seededServer('phone-layout', { cards: 2, chats: 1, quickReplies: false });
  const chars = (await env.api.get<any>('/api/characters')).characters;
  for (let i = 0; i < 30; i++) {
    const tag = await env.api.post<{ id: number }>('/api/tags', { name: `Tag number ${i} with a longer name` });
    await env.api.post('/api/tags/assign', { tag_id: tag.id, character_ids: [chars[0].id] });
  }
  for (const name of ['An extremely long lorebook name that keeps going well past the width of a phone screen', 'Another extremely long lorebook name that also keeps going well past the width of a phone screen']) {
    await env.api.post('/api/lorebooks', { name });
  }
  const chats = await env.api.get<any>('/api/chats');
  chatId = (Array.isArray(chats) ? chats : (chats.chats ?? chats.items))[0].id;
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('the chat lorebook dialog fits the screen', { tag: '@phone' }, async ({ page }) => {
  await page.goto(`${env.server.url}/#/chat/${chatId}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Lorebooks…' }).click();
  const dialog = page.getByRole('dialog', { name: 'Lorebooks' });
  await expect(dialog).toBeVisible();
  await chooseIndex(page.getByRole('combobox', { name: 'Book to attach' }), 1);
  await page.getByRole('button', { name: 'Attach', exact: true }).click();
  const box = await dialog.locator('.dialog').boundingBox();
  const vw = page.viewportSize()!.width;
  expect(box!.x).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width).toBeLessThanOrEqual(vw);
  const overflow = await dialog.locator('.dialog').evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
  const select = (await page.getByRole('combobox', { name: 'Book to attach' }).boundingBox())!;
  expect(select.x + select.width).toBeLessThanOrEqual(box!.x + box!.width);
});

test('the library tag row is capped on a phone and expands on tap', { tag: '@phone' }, async ({ page }, info) => {
  test.skip(info.project.name !== 'phone', 'the cap is phone only');
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  const tags = page.locator('.tags');
  await expect(tags).toBeVisible();
  const vh = page.viewportSize()!.height;
  expect((await tags.boundingBox())!.height).toBeLessThan(vh * 0.25);
  await expect(tags.locator('.chip')).toHaveCount(6);
  await page.getByRole('button', { name: 'All 30 tags' }).click();
  await expect(tags.locator('.chip')).toHaveCount(30);
  await page.getByRole('button', { name: 'Fewer tags' }).click();
  await expect(tags.locator('.chip')).toHaveCount(6);
});

test('alternate greetings span the width of the other fields', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Characters', exact: true }).first().click();
  await page.getByRole('button', { name: 'Open Seed 000' }).click();
  await page.getByRole('button', { name: 'Edit', exact: true }).click();
  await page.getByRole('button', { name: 'Add a greeting' }).click();
  const greeting = page.getByRole('textbox', { name: 'Greeting 2' });
  const first = page.getByRole('textbox', { name: 'First message' });
  const g = (await greeting.boundingBox())!.width;
  const f = (await first.boundingBox())!.width;
  // The remove button takes a little room beside the greeting.
  expect(g).toBeGreaterThan(f - 60);
});

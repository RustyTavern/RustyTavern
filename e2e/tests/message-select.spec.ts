// SPDX-License-Identifier: AGPL-3.0-or-later

// Picking several messages and deleting them at once (#479): select range,
// Shift+click, confirm, undo, and that messages after the run stay. Runs on
// desktop and phone (the phone project matches select.spec.ts).

import { expect, test, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

test.describe.configure({ mode: 'serial' });

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('message-select', { cards: 2, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

const WORDS = ['alpha', 'bravo', 'charlie', 'delta', 'echo'];

/** A fresh chat with five messages of ours after the greeting. */
async function chatWithMessages(title: string): Promise<number> {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const c = await env.api.post<any>('/api/chats', { op_id: `c-${title}-${Date.now()}`, character_id: character });
  const id = c.chat_id as number;
  for (const w of WORDS) await env.api.post(`/api/chats/${id}/messages`, { op_id: `m-${title}-${w}`, text: `${w} ${title}` });
  return id;
}

const texts = async (id: number) =>
  ((await env.api.get<any>(`/api/chats/${id}`)).messages as any[]).map((m) => m.parts[0].content as string);

async function open(page: Page, title: string) {
  await page.goto(env.server.url);
  const chats = page.getByRole('button', { name: /^Chats/ });
  if (await chats.isVisible()) await chats.click();
  // Newest chat first.
  await page.locator('.list .row').first().click();
  await expect(page.getByText(`echo ${title}`, { exact: true })).toBeVisible();
}

function row(page: Page, text: string) {
  return page.locator('article.msg').filter({ has: page.getByText(text, { exact: true }) });
}

async function startOn(page: Page, text: string) {
  await row(page, text).getByRole('button', { name: 'Message actions' }).click();
  await row(page, text).getByRole('button', { name: 'Select messages' }).click();
}

test('select range deletes only the picked run, and undo brings it back', { tag: '@phone' }, async ({ page }) => {
  const title = 'range';
  const id = await chatWithMessages(title);
  await open(page, title);

  await startOn(page, `bravo ${title}`);
  const bar = page.getByRole('toolbar', { name: 'Selected messages' });
  await expect(bar).toContainText('1 selected');
  // The message box steps aside while picking.
  await expect(page.getByRole('textbox', { name: 'Message' })).toHaveCount(0);

  await row(page, `delta ${title}`).click();
  await expect(bar).toContainText('2 selected');
  await bar.getByRole('button', { name: 'Select range' }).click();
  await expect(bar).toContainText('3 selected');
  await expect(row(page, `charlie ${title}`).getByRole('checkbox')).toBeChecked();

  // Cancel in the confirm keeps everything.
  await bar.getByRole('button', { name: 'Delete selected' }).click();
  const dlg = page.getByRole('alertdialog');
  await expect(dlg).toContainText('Delete 3 messages?');
  await dlg.getByRole('button', { name: 'Cancel' }).click();
  expect((await texts(id)).length).toBe(6);

  await bar.getByRole('button', { name: 'Delete selected' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Delete selected' }).click();
  await expect(bar).toHaveCount(0);
  await expect(page.getByText(`charlie ${title}`, { exact: true })).toHaveCount(0);
  // The messages after the run stay.
  await expect(page.getByText(`echo ${title}`, { exact: true })).toBeVisible();
  expect((await texts(id)).slice(1)).toEqual([`alpha ${title}`, `echo ${title}`]);

  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(page.getByText(`charlie ${title}`, { exact: true })).toBeVisible();
  await expect.poll(() => texts(id)).toEqual(expect.arrayContaining(WORDS.map((w) => `${w} ${title}`)));
  expect((await texts(id)).slice(1)).toEqual(WORDS.map((w) => `${w} ${title}`));
});

test('shift+click picks a run through the newest message; undo puts the end back', { tag: '@phone' }, async ({ page, isMobile }) => {
  test.skip(isMobile, 'Shift+click is a keyboard and mouse gesture');
  const title = 'shift';
  const id = await chatWithMessages(title);
  await open(page, title);

  await startOn(page, `charlie ${title}`);
  await row(page, `echo ${title}`).click({ modifiers: ['Shift'] });
  const bar = page.getByRole('toolbar', { name: 'Selected messages' });
  await expect(bar).toContainText('3 selected');
  await bar.getByRole('button', { name: 'Delete selected' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Delete selected' }).click();
  await expect.poll(async () => (await texts(id)).slice(1)).toEqual([`alpha ${title}`, `bravo ${title}`]);

  await page.getByRole('button', { name: 'Undo' }).click();
  await expect(page.getByText(`echo ${title}`, { exact: true })).toBeVisible();
  expect((await texts(id)).slice(1)).toEqual(WORDS.map((w) => `${w} ${title}`));
});

test('Escape leaves selection without deleting', { tag: '@phone' }, async ({ page }) => {
  const title = 'escape';
  const id = await chatWithMessages(title);
  await open(page, title);
  await startOn(page, `alpha ${title}`);
  const bar = page.getByRole('toolbar', { name: 'Selected messages' });
  await expect(bar).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(bar).toHaveCount(0);
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
  expect((await texts(id)).length).toBe(6);
});

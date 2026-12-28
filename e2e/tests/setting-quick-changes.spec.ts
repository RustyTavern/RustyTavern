// SPDX-License-Identifier: AGPL-3.0-or-later

// Changing one setting again before the first change is saved (#921).

import { expect, test, type Page, type Request } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { openSettings } from '../lib/settings.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('setting-quick-changes', { cards: 1, chats: 1, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test.beforeEach(async () => {
  for (const key of ['memory_hide', 'tool_rounds']) await env.api.setUserSetting(key, null);
});

const stored = async (key: string) => (await env.api.get<any>('/api/settings?scope=user')).entries[key]?.value;

/**
 * Slows saves down like a phone on Wi-Fi does. Gives the status of each answer,
 * but only for saves made from now on: an earlier one can be stored while its
 * answer is still on the way, and would count as one of these (#983).
 */
async function slowSaves(page: Page): Promise<number[]> {
  const answers: number[] = [];
  const slowed = new Set<Request>();
  page.on('response', (r) => slowed.has(r.request()) && answers.push(r.status()));
  await page.route('**/api/settings', async (route) => {
    if (route.request().method() === 'POST') {
      slowed.add(route.request());
      await new Promise((r) => setTimeout(r, 150));
    }
    await route.continue();
  });
  return answers;
}

test('a switch pressed twice is back where it was', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Long chats');
  const box = page.getByRole('switch', { name: 'Leave out messages a memory covers' });
  await expect(box).toBeChecked();
  const answers = await slowSaves(page);
  await box.focus();
  await page.keyboard.press('Space');
  await page.keyboard.press('Space');
  await expect.poll(() => answers).toEqual([200, 200]);
  await expect(box).toBeChecked();
  expect(await stored('memory_hide')).not.toBe(false);
  await expect(page.locator('.toast')).toHaveCount(0);
});

test('a number pressed up five times counts every press', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Tools and skills');
  const box = page.locator('[data-setting="tool_rounds"]').getByRole('spinbutton');
  await expect(box).toHaveValue('');
  const answers = await slowSaves(page);
  await box.focus();
  // Slow enough that the first saves are answered between the presses.
  for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowUp', { delay: 60 });
  await expect.poll(() => answers).toEqual([200, 200, 200, 200, 200]);
  await expect(box).toHaveValue('5');
  expect(await stored('tool_rounds')).toBe(5);
  await expect(page.locator('.toast')).toHaveCount(0);
});

test('a change made elsewhere between two quick ones is kept and said', async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page, 'Tools and skills');
  const box = page.locator('[data-setting="tool_rounds"]').getByRole('spinbutton');
  await expect(box).toHaveValue('');
  const answers = await slowSaves(page);
  let saves = 0;
  await page.route('**/api/settings', async (route) => {
    if (route.request().method() === 'POST' && ++saves === 2) await env.api.setUserSetting('tool_rounds', 12);
    await route.fallback();
  });
  await box.focus();
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowUp');
  await expect.poll(() => answers).toEqual([200, 409]);
  await expect(page.getByText(/changed in another tab/)).toBeVisible();
  await expect(box).toHaveValue('12');
  expect(await stored('tool_rounds')).toBe(12);
});

test("a chat's own setting counts every press too", async ({ page }) => {
  const character = (await env.api.get<any>('/api/characters')).characters[0].id;
  const chat = (await env.api.post<any>('/api/chats', { character_id: character })).chat_id as number;
  await page.goto(`${env.server.url}/#/chat/${chat}`);
  await page.getByRole('button', { name: 'Chat menu' }).click();
  await page.getByRole('menuitem', { name: 'Summary…' }).click();
  const panel = page.getByRole('dialog', { name: 'Summary' });
  await panel.getByText('Settings', { exact: true }).click();
  const box = panel.getByRole('spinbutton', { name: 'Longest summary' });
  await box.fill('900');
  await box.blur();
  const own = async () => (await env.api.get<any>(`/api/settings?scope=chat:${chat}`)).entries.summary_max_tokens?.value;
  await expect.poll(own).toBe(900);
  const answers = await slowSaves(page);
  await box.focus();
  for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowUp', { delay: 60 });
  await expect.poll(() => answers).toEqual([200, 200, 200, 200]);
  await expect(box).toHaveValue('904');
  expect(await own()).toBe(904);
});

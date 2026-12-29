// SPDX-License-Identifier: AGPL-3.0-or-later

// The Long chats page (#890): the settings for the summary, memories and
// trackers in one place, what was changed there and Reset. What the settings
// do is in the specs of each. Runs on desktop and phone.

import { expect, test, type Locator, type Page } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';
import { openFold, openSettings, settingsPage } from '../lib/settings.ts';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('long-chats', { cards: 1, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Yes.', delayMs: 1 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

// The desktop and phone runs share the server.
test.beforeEach(async () => {
  for (const key of Object.keys(await stored())) {
    if (/^(summary|memory|tracker|recall)_|^history_/.test(key)) await env.api.setUserSetting(key, null);
  }
});

const stored = async () => (await env.api.get<any>('/api/settings?scope=user')).entries as Record<string, { value: unknown; rev: number }>;
const row = (page: Page, key: string): Locator => page.locator(`[data-setting="${key}"]`);
const fold = (page: Page, name: string): Locator => page.locator('details').filter({ has: page.locator('summary', { hasText: name }) });

async function openPage(page: Page) {
  await page.goto(env.server.url);
  await openSettings(page, 'Long chats');
}

async function type(box: Locator, text: string) {
  await box.fill(text);
  await box.blur();
}

test('a changed value is marked, and Reset brings the built-in one back', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  const newest = row(page, 'history_keep_newest');
  const box = page.getByRole('spinbutton', { name: 'Always send the newest' });
  await expect(box).toHaveCount(1);
  await expect(box).toHaveValue('1');
  await expect(newest).not.toContainText('Changed by you');

  const sent: any[] = [];
  page.on('request', (r) => r.method() === 'POST' && r.url().endsWith('/api/settings') && sent.push(r.postDataJSON()));
  await type(box, '3');
  await expect(newest).toContainText('Changed by you');
  await expect(box).toHaveAccessibleDescription(/messages.*Changed by you/);
  const entry = (await stored()).history_keep_newest;
  expect(entry.value).toBe(3);

  await newest.getByRole('button', { name: 'Reset Always send the newest' }).click();
  await expect(box).toHaveValue('1');
  await expect(box).toBeFocused();
  await expect(newest).not.toContainText('Changed by you');
  expect((await stored()).history_keep_newest).toBeUndefined();
  // Each saved its own key only, from the revision it had read.
  expect(sent.map((s) => s.changes)).toEqual([
    [{ scope: 'user', key: 'history_keep_newest', value: 3, base_rev: 0 }],
    [{ scope: 'user', key: 'history_keep_newest', value: null, base_rev: entry.rev }],
  ]);
});

test('Reset right after typing resets, also when saving is slow', { tag: '@phone' }, async ({ page }) => {
  await env.api.setUserSetting('history_keep_newest', 3);
  await openPage(page);
  const newest = row(page, 'history_keep_newest');
  const box = page.getByRole('spinbutton', { name: 'Always send the newest' });
  const answers: number[] = [];
  page.on('response', (r) => r.url().endsWith('/api/settings') && r.request().method() === 'POST' && answers.push(r.status()));
  await page.route('**/api/settings', async (route) => {
    if (route.request().method() === 'POST') await new Promise((r) => setTimeout(r, 150));
    await route.continue();
  });
  // Without leaving the box: the click on Reset does that, which saves the 7.
  await box.fill('7');
  await newest.getByRole('button', { name: 'Reset Always send the newest' }).click();
  await expect.poll(() => answers).toEqual([200, 200]);
  await expect(box).toHaveValue('1');
  await expect(newest).not.toContainText('Changed by you');
  expect((await stored()).history_keep_newest).toBeUndefined();

  // The built-in number typed over another, then Reset.
  await type(box, '3');
  await expect(newest).toContainText('Changed by you');
  await box.fill('1');
  await newest.getByRole('button', { name: 'Reset Always send the newest' }).click();
  await expect(newest).not.toContainText('Changed by you');
  await expect.poll(() => answers).toEqual([200, 200, 200, 200, 200]);
  await expect(box).toHaveValue('1');
});

test('a reset after a change made elsewhere is still a conflict', async ({ page }) => {
  await env.api.setUserSetting('history_keep_newest', 3);
  await openPage(page);
  const newest = row(page, 'history_keep_newest');
  const box = page.getByRole('spinbutton', { name: 'Always send the newest' });
  await expect(box).toHaveValue('3');
  // The other change is stored after this page sent nothing yet, and before its saves arrive.
  let first = true;
  await page.route('**/api/settings', async (route) => {
    if (route.request().method() === 'POST' && first) {
      first = false;
      await env.api.setUserSetting('history_keep_newest', 5);
    }
    await route.continue();
  });
  await box.fill('7');
  await newest.getByRole('button', { name: 'Reset Always send the newest' }).click();
  await expect(page.getByText(/changed in another tab/).first()).toBeVisible();
  await expect(box).toHaveValue('5');
  expect((await stored()).history_keep_newest.value).toBe(5);
});

test('a number that is off says so', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  const summary = page.getByRole('spinbutton', { name: 'Update the summary after' });
  const trackers = page.getByRole('spinbutton', { name: 'Update trackers every' });
  await expect(summary).toHaveValue('');
  await expect(summary).toHaveAttribute('placeholder', 'Off');
  await expect(trackers).toHaveValue('1');

  await type(trackers, '0');
  await expect(row(page, 'tracker_every')).toContainText('Changed by you');
  await expect(trackers).toHaveValue('');
  await expect(trackers).toHaveAttribute('placeholder', 'Off');
  await expect(trackers).toHaveAttribute('aria-valuetext', 'Off');
  expect((await stored()).tracker_every.value).toBe(0);

  // A lone "-" is no number: nothing is saved, and Off shows again.
  await summary.focus();
  await page.keyboard.type('-');
  await summary.blur();
  expect(await summary.evaluate((el: HTMLInputElement) => el.validity.badInput)).toBe(false);
  expect((await stored()).summary_auto_every).toBeUndefined();

  await type(summary, '20');
  await expect(row(page, 'summary_auto_every')).toContainText('Changed by you');
  await type(summary, '');
  await expect(row(page, 'summary_auto_every')).not.toContainText('Changed by you');
  await expect.poll(async () => (await stored()).summary_auto_every).toBeUndefined();
});

test('a fold counts its settings and the changed ones, and stays as it was left', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  const more = fold(page, 'More tracker settings');
  await expect(more.locator('summary')).toContainText('4 settings');
  await expect(more.locator('summary')).not.toContainText('changed');
  await expect(row(page, 'tracker_depth')).toBeHidden();

  // With the keyboard.
  await more.locator('summary').focus();
  await page.keyboard.press('Enter');
  const inPrompt = page.getByRole('switch', { name: 'Send trackers to the model' });
  await expect(inPrompt).toBeChecked();
  await inPrompt.focus();
  await page.keyboard.press('Space');
  await expect(inPrompt).not.toBeChecked();
  await expect(more.locator('summary')).toContainText('1 changed');
  await expect.poll(async () => (await stored()).tracker_in_prompt?.value).toBe(false);
  await type(page.getByRole('spinbutton', { name: 'Tracker depth' }), '4');
  await expect(more.locator('summary')).toContainText('2 changed');

  // The browser reports a fold just after it moved, so wait before leaving the page.
  const kept = () => page.evaluate(() => localStorage.getItem('rt.folds'));
  await expect.poll(kept).toContain('trackers');
  await openPage(page);
  await expect(more).toHaveAttribute('open');
  await expect(fold(page, 'More memory settings')).not.toHaveAttribute('open');
  await more.locator('summary').click();
  await expect(row(page, 'tracker_depth')).toBeHidden();
  await expect.poll(kept).not.toContain('trackers');
  await openPage(page);
  await expect(more.locator('summary')).toContainText('2 changed');
  await expect(more).not.toHaveAttribute('open');
});

test('the find box opens the fold a setting is in', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await openSettings(page);
  const find = page.getByRole('searchbox', { name: 'Find a setting' });
  await find.fill('longest update');
  await find.press('Enter');
  await expect(settingsPage(page, 'Long chats')).toBeVisible();
  await expect(page.locator('[data-marked]')).toHaveAttribute('data-setting', 'tracker_max_tokens');
  await expect(page.getByRole('spinbutton', { name: 'Longest update' })).toBeInViewport();
  await expect(fold(page, 'More tracker settings')).toHaveAttribute('open');
});

test('picks and texts are saved and reset too', { tag: '@phone' }, async ({ page }) => {
  await openPage(page);
  await openFold(page, 'More summary settings');
  const depth = page.getByRole('spinbutton', { name: 'Messages from the end' });
  await expect(depth).toHaveCount(0);
  await choose(page.getByRole('combobox', { name: 'Place the summary' }), 'Inside the history');
  await expect(depth).toHaveValue('4');
  await row(page, 'summary_position').getByRole('button', { name: /^Reset/ }).click();
  await expect(depth).toHaveCount(0);
  await expect(page.getByRole('combobox', { name: 'Place the summary' })).toBeFocused();

  await openFold(page, 'More tracker settings');
  const connection = (await env.api.get<any[]>('/api/connections'))[0];
  await choose(page.getByRole('combobox', { name: 'Connection for trackers' }), connection.name);
  await expect.poll(async () => (await stored()).tracker_connection?.value).toBe(connection.id);

  await openFold(page, 'More memory settings');
  const prompt = page.getByRole('textbox', { name: 'Memory prompt' });
  await type(prompt, 'Briefly.');
  await row(page, 'memory_prompt').getByRole('button', { name: /^Reset/ }).click();
  await expect(prompt).toHaveValue('');
  await expect.poll(async () => (await stored()).memory_prompt).toBeUndefined();
});

test('the page fits the screen width with everything open and changed', { tag: '@phone' }, async ({ page }) => {
  for (const [key, value] of Object.entries({ summary_position: 'depth', summary_max_tokens: 700, tracker_every: 0, memory_prompt: 'x'.repeat(300) })) await env.api.setUserSetting(key, value);
  await openPage(page);
  for (const name of ['More summary settings', 'More memory settings', 'More tracker settings']) await openFold(page, name);
  await expect(row(page, 'summary_max_tokens')).toContainText('Changed by you');
  const over = await page.locator('.long-chats, .long-chats *').evaluateAll((els) => els.filter((e) => e.getBoundingClientRect().right > innerWidth + 1).length);
  expect(over).toBe(0);
});

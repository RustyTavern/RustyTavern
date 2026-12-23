// SPDX-License-Identifier: AGPL-3.0-or-later

// The model can stop to ask the user something. The reply waits, also
// across a reload, and any device can answer (EXT-05).

import { type Page, expect, test } from '@playwright/test';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { choose } from '../lib/select.ts';
import { cleanScratch } from '../lib/server.ts';

const ASK = 'Two doors. <tool_call>{"name":"ask_user","arguments":{"question":"Which door do you take?","choices":["Left","Right"]}}</tool_call>';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('model-questions', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ reply: 'It opens.' });
  await env.api.post('/api/endpoints/approve', { url: model.url });
  await env.api.post('/api/connections', { url: model.url });
  await env.api.post('/api/settings', { changes: [{ scope: 'user', key: 'tool.ask_user', value: 'always', base_rev: 0 }] });
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function openChat(page: Page) {
  await page.goto(env.server.url);
  await page.locator('.list button.row').filter({ hasText: 'Seed 000' }).click();
}

async function say(page: Page, text: string) {
  model.setReplies([ASK]);
  await page.getByRole('textbox', { name: 'Message' }).fill(text);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
}

const last = (page: Page) => page.locator('article.msg').last();
const question = (page: Page) => last(page).getByRole('group', { name: 'Question from the model' });

test('questions are turned off and on in Settings', { tag: '@phone' }, async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings' }).first().click();
  await page.getByRole('button', { name: 'Tools…' }).click();
  const select = page.getByRole('combobox', { name: 'Permission for Ask you questions' });
  const saved = async () => (await env.api.get<{ name: string; permission: string }[]>('/api/tools')).find((x) => x.name === 'ask_user')?.permission;
  await expect(select).toContainText('On');
  await choose(select, 'Off');
  await expect.poll(saved).toBe('off');
  await choose(select, 'On');
  await expect.poll(saved).toBe('always');
});

test('a choice answers the question on another device', { tag: '@phone' }, async ({ page, browser }) => {
  await openChat(page);
  await say(page, 'I look around.');
  await expect(question(page)).toContainText('Which door do you take?');
  await expect(page.getByText('The reply goes on when you answer.')).toBeVisible();

  const context = await browser.newContext();
  const other = await context.newPage();
  await openChat(other);
  await question(other).getByRole('button', { name: 'Right', exact: true }).click();
  for (const p of [other, page]) {
    await expect(last(p)).toContainText('It opens.');
    await expect(question(p)).toContainText('You answered: Right');
    await expect(question(p).getByRole('button')).toHaveCount(0);
  }
  await context.close();
  expect(model.requests.at(-1).prompt as string).toContain('Right');
});

test('a question and a half-typed answer survive a reload', { tag: '@phone' }, async ({ page }) => {
  await openChat(page);
  await say(page, 'And now?');
  const box = question(page).getByRole('textbox', { name: 'Your answer' });
  await box.fill('I climb through the window');
  // Drafts reach IndexedDB a moment after the last keystroke.
  await page.waitForTimeout(800);
  await page.reload();
  await expect(box).toHaveValue('I climb through the window');
  await question(page).getByRole('button', { name: 'Answer', exact: true }).click();
  await expect(last(page)).toContainText('It opens.');
  await expect(question(page)).toContainText('You answered: I climb through the window');
  expect(model.requests.at(-1).prompt as string).toContain('I climb through the window');
  await page.reload();
  await expect(question(page)).toContainText('You answered: I climb through the window');
});

test('Skip goes on without an answer', { tag: '@phone' }, async ({ page }) => {
  await openChat(page);
  await say(page, 'Once more.');
  await question(page).getByRole('button', { name: 'Skip' }).click();
  await expect(last(page)).toContainText('It opens.');
  await expect(question(page)).toContainText('Not answered');
});

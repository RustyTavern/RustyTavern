// SPDX-License-Identifier: AGPL-3.0-or-later

// Connections locked to a character or chat (GEN-07), through the chat bar,
// against two fake backends so each reply shows which one answered.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let alpha: FakeModel;
let beta: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('locks', { cards: 2, chats: 1, quickReplies: false });
  alpha = await startFakeModel({ kind: 'kobold', reply: 'Alpha answers here.', delayMs: 5 });
  beta = await startFakeModel({ kind: 'kobold', reply: 'Beta answers here.', delayMs: 5 });
  await env.api.addConnection(alpha.url, { name: 'Alpha' });
  await env.api.addConnection(beta.url, { name: 'Beta' });
});

test.afterAll(async () => {
  await env?.server.stop();
  await alpha?.close();
  await beta?.close();
  cleanScratch();
});

async function openChat(page: import('@playwright/test').Page) {
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

async function say(page: import('@playwright/test').Page, text: string) {
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill(text);
  await box.press('Enter');
}

test('the chat bar shows the connection and where it comes from, and a lock picks the backend', async ({ page }) => {
  await openChat(page);
  const bar = page.getByTestId('chat-connection');
  await expect(bar).toContainText('Alpha');
  await expect(bar).toContainText('first in the list');

  // Lock the character to Beta.
  await bar.click();
  const dialog = page.getByRole('dialog', { name: 'Connection and preset' });
  await dialog.getByRole('combobox', { name: 'Connection for This character' }).selectOption({ label: 'Beta' });
  await expect(dialog.getByTestId('chat-connection-now')).toContainText('Replies use Beta (set on the character)');
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(bar).toContainText('Beta');
  await expect(bar).toContainText('set on the character');

  await say(page, 'Who answers?');
  await expect(page.getByText('Beta answers here.', { exact: true })).toBeVisible();
  expect(beta.requests.length).toBe(1);
  expect(alpha.requests.length).toBe(0);

  // A chat lock beats the character's.
  await bar.click();
  await dialog.getByRole('combobox', { name: 'Connection for This chat' }).selectOption({ label: 'Alpha' });
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(bar).toContainText('set on this chat');
  await say(page, 'And now?');
  await expect(page.getByText('Alpha answers here.', { exact: true })).toBeVisible();
  expect(alpha.requests.length).toBe(1);
  expect(beta.requests.length).toBe(1);
});

test('when the locked connection is unreachable the reply fails by name and offers the default', async ({ page }) => {
  await openChat(page);
  const bar = page.getByTestId('chat-connection');
  await bar.click();
  const dialog = page.getByRole('dialog', { name: 'Connection and preset' });
  await dialog.getByRole('combobox', { name: 'Connection for This chat' }).selectOption({ label: 'Beta' });
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(bar).toContainText('Beta');
  await beta.close();

  await say(page, 'Anyone there?');
  const error = page.locator('.gen-error');
  await expect(error).toContainText('"Beta"');
  await expect(error).toContainText('set on this chat');
  await expect(error).toContainText('"Alpha"');
  // Nothing was sent to Alpha behind the user's back: only the reply in
  // the first test.
  expect(alpha.requests.length).toBe(1);

  await error.getByRole('button', { name: 'Reply with Alpha' }).click();
  await expect(page.getByText('Alpha answers here.', { exact: true })).toHaveCount(2);
  expect(alpha.requests.length).toBe(2);
  await expect(error).toHaveCount(0);
  // The lock itself is unchanged.
  await expect(bar).toContainText('Beta');
});

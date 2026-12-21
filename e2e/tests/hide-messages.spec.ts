// SPDX-License-Identifier: AGPL-3.0-or-later

// Hiding messages (#481): by slash command and by the message actions icon.
// A hidden message stays in the chat and is left out of the prompt.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let kobold: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('hide-messages', { cards: 3, chats: 2, quickReplies: false });
  kobold = await startFakeModel({ kind: 'kobold', reply: 'The lantern flickers twice.', delayMs: 10 });
});

test.afterAll(async () => {
  await env?.server.stop();
  await kobold?.close();
  cleanScratch();
});

test('hide and unhide by command and by icon change the prompt, not the chat', async ({ page }) => {
  await env.api.addConnection(kobold.url);
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  const badges = page.locator('.tag', { hasText: /^hidden$/ });
  const send = async (text: string) => {
    await box.fill(text);
    await box.press('Enter');
  };
  const promptOf = (n: number) => String(kobold.requests[n].prompt);

  await send('Alpha marker.');
  await expect(page.getByText('The lantern flickers twice.', { exact: true })).toBeVisible();
  await expect(badges).toHaveCount(0);

  // /hide with no number hides the last message, the reply.
  await send('/hide');
  await expect(badges).toHaveCount(1);
  await expect(page.getByText('The lantern flickers twice.', { exact: true })).toBeVisible();

  // The icon hides my message.
  const mine = page.locator('article.msg', { hasText: 'Alpha marker.' });
  await mine.getByRole('button', { name: 'Message actions' }).click();
  await mine.getByRole('button', { name: 'Hide from the model' }).click();
  await expect(badges).toHaveCount(2);
  await expect(page.getByText('Alpha marker.', { exact: true })).toBeVisible();

  await send('Beta marker.');
  await expect(page.getByText('Beta marker.', { exact: true })).toBeVisible();
  await expect.poll(() => kobold.requests.length).toBe(2);
  expect(promptOf(1)).toContain('Beta marker.');
  expect(promptOf(1)).not.toContain('Alpha marker.');
  expect(promptOf(1)).not.toContain('The lantern flickers twice.');

  // The icon shows it again.
  await mine.getByRole('button', { name: 'Message actions' }).click();
  await mine.getByRole('button', { name: 'Send to the model again' }).click();
  await expect(badges).toHaveCount(1);

  // A bad number says so and changes nothing.
  await send('/hide 9999');
  await expect(page.getByText(/There is no message 9999/)).toBeVisible();
  await expect(badges).toHaveCount(1);
  await box.fill('');

  await send('/unhide all');
  await expect(badges).toHaveCount(0);
  await send('Gamma marker.');
  await expect.poll(() => kobold.requests.length).toBe(3);
  expect(promptOf(2)).toContain('Alpha marker.');
});

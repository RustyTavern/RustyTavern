// SPDX-License-Identifier: AGPL-3.0-or-later

// Add a message without asking for a reply (#506): the menu action stores
// the message and starts no generation; the Reply button then answers the run.

import { expect, type Page, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { cardPng } from '../lib/seed.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('add-without-reply', { cards: 1, chats: 1, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Understood, all of it.', delayMs: 5 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

async function openChat(page: Page) {
  await page.goto(env.server.url);
  await page.locator('.list .row').first().click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();
}

async function addOnly(page: Page) {
  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: 'Add without asking for a reply' }).click();
}

test('adds several messages with no reply, then Reply answers them all', async ({ page }) => {
  await openChat(page);
  const box = page.getByRole('textbox', { name: 'Message' });

  await page.getByRole('button', { name: 'More actions' }).click();
  await expect(page.getByRole('menuitem', { name: 'Add without asking for a reply' })).toBeDisabled();
  await page.keyboard.press('Escape');

  await box.fill('The rain starts.');
  await addOnly(page);
  await expect(page.getByText('The rain starts.', { exact: true })).toBeVisible();
  await expect(box).toHaveValue('');
  await page.locator('input[type=file]').setInputFiles({ name: 'a.png', mimeType: 'image/png', buffer: cardPng({ name: 'Pic', imageSeed: 3, size: 32 }) });
  await expect(page.locator('.attached img')).toHaveCount(1);
  await box.fill('A door creaks.');
  await addOnly(page);
  await expect(page.getByText('A door creaks.', { exact: true })).toBeVisible();
  await expect(page.locator('.images img')).toHaveCount(1);
  await page.waitForTimeout(500);
  expect(model.requests.length).toBe(0);

  await page.getByRole('button', { name: 'Reply', exact: true }).click();
  await expect(page.getByText('Understood, all of it.', { exact: true })).toBeVisible();
  expect(model.requests.length).toBe(1);
  const prompt = String(model.requests[0].prompt);
  expect(prompt).toContain('The rain starts.');
  expect(prompt).toContain('A door creaks.');
});

test('normal send still asks for a reply', async ({ page }) => {
  await openChat(page);
  const before = model.requests.length;
  await page.getByRole('textbox', { name: 'Message' }).fill('Hello again.');
  await page.getByRole('button', { name: 'Send' }).click();
  await expect(page.getByText('Understood, all of it.', { exact: true })).toHaveCount(2);
  expect(model.requests.length).toBe(before + 1);
});

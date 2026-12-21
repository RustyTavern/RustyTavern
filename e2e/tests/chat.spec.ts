// SPDX-License-Identifier: AGPL-3.0-or-later

// Sending a message and getting a streamed reply, through the UI, against
// the fake model server. Replaces the runbook's "can I send a message"
// checks, which needed a real KoboldCpp.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

test.describe.configure({ mode: 'serial' });

let env: Env;
let kobold: FakeModel;
let openai: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('chat', { cards: 3, chats: 2, quickReplies: false });
  kobold = await startFakeModel({ kind: 'kobold', reply: 'The lantern flickers twice. Then the door opens.', delayMs: 120 });
  openai = await startFakeModel({ kind: 'openai', reply: 'A chat model answers in kind.', delayMs: 10 });
});

test.afterAll(async () => {
  await env?.server.stop();
  await kobold?.close();
  await openai?.close();
  cleanScratch();
});

test('a message sent in the UI gets a streamed reply from KoboldCpp, saved on the server', async ({ page }) => {
  const conn = await env.api.addConnection(kobold.url);
  expect(conn.kind).toBe('koboldcpp');

  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await expect(box).toBeVisible();
  const before = (await box.boundingBox())!.height;

  await box.fill('Knock on the door.');
  await box.press('Enter');

  // Streams: part of the reply shows before all of it.
  await expect(page.getByText('Knock on the door.', { exact: true }).first()).toBeVisible();
  await page.waitForFunction(() =>
    [...document.querySelectorAll('p')].some((p) => p.textContent!.startsWith('The lantern') && !p.textContent!.endsWith('opens.')),
  );
  await expect(page.getByText('The lantern flickers twice. Then the door opens.', { exact: true })).toBeVisible();
  // The sent message can show twice for a moment, as pending and as stored
  // (#366), but must settle to once.
  await expect(page.getByText('Knock on the door.', { exact: true })).toHaveCount(1);
  await expect(page.getByText('The lantern flickers twice. Then the door opens.', { exact: true })).toHaveCount(1);

  // The message box is empty, still usable and did not collapse.
  await expect(box).toHaveValue('');
  await expect(box).toBeEditable();
  expect((await box.boundingBox())!.height).toBeGreaterThanOrEqual(before - 1);

  // The server has both messages, not just the page.
  const chats = await env.api.get<any[]>('/api/chats');
  const chat = chats.find((c) => c.members.includes('Seed 000'));
  const full = await env.api.get<any>(`/api/chats/${chat.id}`);
  const texts = JSON.stringify(full);
  expect(texts).toContain('Knock on the door.');
  expect(texts).toContain('The lantern flickers twice. Then the door opens.');
  expect(kobold.requests.length).toBe(1);
  expect(String(kobold.requests[0].prompt)).toContain('Knock on the door.');
});

test('the chat list shows the reply as the preview after a reload', async ({ page }) => {
  await page.goto(env.server.url);
  const chats = await env.api.get<any[]>('/api/chats');
  const chat = chats.find((c) => c.members.includes('Seed 000'));
  expect(chat.last_preview).toContain('door opens');
  await expect(page.getByRole('button', { name: /Seed 000: .*door opens/ })).toBeVisible();
});

test('an OpenAI-compatible chat completions backend streams too', async ({ page }) => {
  const conn = await env.api.addConnection(`${openai.url}/v1`, { kind: 'openai_chat' });
  expect(conn.kind).toBe('openai_chat');
  const id = conn.id ?? conn.connection?.id;
  await env.api.setUserSetting('connection', id);

  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 001' }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('Say something.');
  await box.press('Enter');
  await expect(page.getByText('A chat model answers in kind.', { exact: true })).toBeVisible();
  expect(openai.requests.at(-1).messages.at(-1).content).toContain('Say something.');
});

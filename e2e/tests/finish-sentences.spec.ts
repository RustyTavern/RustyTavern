// SPDX-License-Identifier: AGPL-3.0-or-later

// Finish cut-off sentences (#491): turned on in Settings > Generation, a
// reply cut off by a tiny reply length is completed to the end of its
// sentence, in the same message, from the same prompt.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let kobold: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('finish-sentences', { cards: 1, chats: 1, quickReplies: false });
  kobold = await startFakeModel({ kind: 'kobold', reply: 'The lantern flickers twice. Then the door opens.', delayMs: 20 });
  await env.api.addConnection(kobold.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await kobold?.close();
  cleanScratch();
});

test('a reply cut off by the reply length ends at a sentence boundary', async ({ page }) => {
  await page.goto(env.server.url);
  await page.getByRole('button', { name: 'Settings', exact: true }).filter({ visible: true }).first().click();
  await page.getByRole('button', { name: 'Generation and presets…', exact: true }).click();

  const length = page.getByRole('spinbutton', { name: 'Reply length (tokens)' });
  await length.fill('3');
  await length.blur();
  await page.getByTestId('gen-finish_sentences').click();
  await page.getByRole('listbox').getByRole('option', { name: 'On', exact: true }).click();
  await expect(page.getByTestId('gen-finish_sentences')).toContainText('On');
  await expect
    .poll(async () => {
      const v = await env.api.get<any>('/api/settings?scope=user');
      return [v.entries.max_tokens?.value, v.entries.finish_sentences?.value];
    })
    .toEqual([3, true]);

  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Seed 000' }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await box.fill('Knock on the door.');
  await box.press('Enter');

  await expect(page.getByText('The lantern flickers twice.', { exact: true })).toBeVisible();
  await expect(page.getByText('Then the door opens.')).toHaveCount(0);

  // The server has one message with the finished sentence, made from the
  // first prompt plus the cut-off text.
  const chats = await env.api.get<any[]>('/api/chats');
  const chat = await env.api.get<any>(`/api/chats/${chats.find((c) => c.members.includes('Seed 000')).id}`);
  const last = chat.messages[chat.messages.length - 1];
  expect(last.parts[0].content).toBe('The lantern flickers twice.');
  expect(last.parts[0].content).toMatch(/[.!?]["'*)\]]*$/);
  expect(kobold.requests.length).toBe(2);
  expect(kobold.requests[0].max_length).toBe(3);
  expect(kobold.requests[1].max_length).toBe(40);
  expect(kobold.requests[1].prompt).toBe(`${kobold.requests[0].prompt}The lantern flickers`);
});

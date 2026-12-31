// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #998: a character added to a chat before the first message answers
// as itself. The prompt says whose turn it is, and the inspector shows it.

import { expect, test } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cardPng } from '../lib/seed.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('group-turn', { cards: 0, chats: 0, quickReplies: false });
  for (const [i, name] of ['Mara', 'Tobin'].entries()) {
    const png = cardPng({ name, imageSeed: i + 1, firstMessage: `${name} waves.`, scenario: `${name} is at home.` });
    await env.api.call('POST', `/api/characters/import?filename=${name}.png&op_id=${opId()}`, png);
  }
  model = await startFakeModel({ kind: 'kobold', reply: 'Aye.', delayMs: 5 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

test('a character added before the first message answers as itself', async ({ page }) => {
  const chars = (await env.api.get<any>('/api/characters')).characters as any[];
  await env.api.post('/api/chats', { character_id: chars.find((c) => c.name === 'Mara').id });
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: 'Mara' }).click();
  const box = page.getByRole('textbox', { name: 'Message' });
  await expect(box).toBeVisible();

  await page.getByRole('button', { name: 'Characters in this chat' }).click();
  const panel = page.getByRole('dialog');
  await panel.getByRole('button', { name: 'Add a character…' }).click();
  await panel.getByRole('option', { name: 'Tobin' }).click();
  await expect(panel.getByRole('button', { name: 'Remove' })).toHaveCount(2);
  await panel.getByRole('button', { name: 'Close' }).click();

  // Naming Tobin makes it his turn.
  await box.fill('Good evening, Tobin.');
  await box.press('Enter');
  const msgs = page.locator('article.msg');
  await expect(msgs).toHaveCount(3);
  await expect(msgs.last()).toContainText('Tobin');
  await expect(msgs.last()).toContainText('Aye.');
  const sent = model.requests.at(-1).prompt as string;
  expect(sent).toContain('Mara: Mara waves.');
  expect(sent).toContain('What Mara said and did is not something Tobin said or did.');
  expect(sent).toContain("Write only Tobin's next message");
  // His card names another place, and he is new here (#1008).
  expect(sent).toContain('Tobin is at home.');
  expect(sent).toContain(
    "Unless You's last message says otherwise, Tobin has come to where Mara and You are, and is with them now.",
  );

  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: /See and edit the prompt/ }).click();
  await expect(page.getByRole('dialog').getByText('whose turn it is')).toBeVisible();
});

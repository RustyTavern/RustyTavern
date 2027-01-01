// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #1181: what the model adds to a message of the user must not tell its
// listeners what was whispered to somebody else.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

const SECRET = 'The locket opens the crypt.';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('whisper-continue', { cards: 2, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'it rained.', delayMs: 5 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

/** A group where only the first member heard the secret. */
async function groupWithASecret() {
  const members = (await env.api.get<any>('/api/characters')).characters.map((c: any) => c.id) as number[];
  const { chat_id: chat } = await env.api.post('/api/chats/group', { character_ids: members });
  const say = (text: string, heard_by: number[]) => env.api.post(`/api/chats/${chat}/messages`, { text, heard_by });
  await say(SECRET, [members[0]]);
  const last = async () => (await env.api.get<any>(`/api/chats/${chat}`)).messages.at(-1);
  return { chat, members, say, last };
}

/** Picks Continue in the message box's menu, and waits for the text. */
async function continueLast(page: import('@playwright/test').Page, chat: number, last: () => Promise<any>) {
  await page.goto(env.server.url);
  const { title } = await env.api.get<any>(`/api/chats/${chat}`);
  await page.locator('.list .row').filter({ hasText: title }).first().click();
  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: 'Continue the last reply' }).click();
  await expect.poll(async () => (await last()).parts[0].content).toContain('it rained.');
  return model.requests.at(-1).prompt as string;
}

scenario('continuing a whisper brings in no words of a whisper to another member', async ({ page }) => {
  const group = await Given('a whisper to the first member', groupWithASecret);
  await And('a whisper to the second', () => group.say('And then', [group.members[1]]));

  const prompt = await When('the user continues the second whisper', () => continueLast(page, group.chat, group.last));

  await Then('the prompt has no words of the first', () => expect(prompt).not.toContain(SECRET));
  await And('only the second member hears the message', async () => expect((await group.last()).heard_by).toEqual([group.members[1]]));
});

scenario('continuing a message for everyone brings in no private words', async ({ page }) => {
  const group = await Given('a whisper to the first member', groupWithASecret);
  await And('a message for everyone', () => group.say('And then', []));

  const prompt = await When('the user continues that message', () => continueLast(page, group.chat, group.last));

  await Then('the prompt has no words of the whisper', () => expect(prompt).not.toContain(SECRET));
  await And('everyone still hears the message', async () => expect((await group.last()).heard_by ?? []).toEqual([]));
});

// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #1263: a prompt that is open to be edited already has the words of a
// message. When the user makes that message private in another tab and then
// sends the prompt, the reply is not for the others.

import { type Page, expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

const SECRET = 'The locket opens the crypt.';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('whisper-edited', { cards: 3, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Aye.', delayMs: 5 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

/** A group of three, open in the page, where everybody heard the secret. */
async function groupWithASecret(page: Page) {
  const ids = (await env.api.get<any>('/api/characters')).characters.map((c: any) => c.id) as number[];
  const { chat_id: chat } = await env.api.post('/api/chats/group', { character_ids: ids });
  await env.api.post('/api/settings', { changes: [{ scope: `chat:${chat}`, key: 'turn_order', value: 'list', base_rev: 0 }] });
  await env.api.post(`/api/chats/${chat}/messages`, { text: SECRET });
  const view = () => env.api.get<any>(`/api/chats/${chat}`);
  const { title, members } = await view();
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: title }).first().click();
  await expect(page.locator('article').filter({ hasText: SECRET })).toBeVisible();
  const dialog = page.getByRole('dialog', { name: 'Prompt' });
  return {
    dialog,
    last: async () => (await view()).messages.at(-1),
    async openPrompt() {
      await page.getByRole('button', { name: 'More actions' }).click();
      await page.getByRole('menuitem', { name: /See and edit the prompt/ }).click();
      await dialog.getByRole('tab', { name: 'Edit' }).click();
    },
    async edit() {
      const text = dialog.getByRole('textbox');
      await text.fill(`Be brief.\n${await text.inputValue()}`);
    },
    /** In another tab. Only a member who does not speak next hears it. */
    async makePrivate(speaker: number) {
      const m = (await view()).messages.find((x: any) => x.parts[0].content === SECRET);
      const hears = (members as any[]).map((x) => x.character_id).find((c) => c !== speaker) as number;
      await env.api.post(`/api/messages/${m.id}/edit`, { base_rev: m.rev, heard_by: [hears] });
      return [hears, speaker].sort((a, b) => a - b);
    },
    async send() {
      const before = model.requests.length;
      await dialog.getByRole('button', { name: 'Send edited prompt' }).click();
      await expect.poll(async () => model.requests.length > before && (await view()).messages.at(-1).status).toBe('complete');
    },
    /** Who speaks next, by the turn order of the chat. */
    speaker: (members as any[])[0].character_id as number,
    tag: page.locator('article').last().getByRole('button', { name: /^Only .+, .+ hear this$/ }),
  };
}

scenario('a reply from a prompt edited before a message was made private is not for everybody', async ({ page }) => {
  const group = await Given('a message everybody heard', () => groupWithASecret(page));
  await And('its words in a prompt the user edits', async () => {
    await group.openPrompt();
    await group.edit();
    await expect(group.dialog.getByRole('textbox')).toHaveValue(new RegExp(SECRET));
  });
  const both = await And('the message made private in another tab', () => group.makePrivate(group.speaker));

  await When('the user sends the edited prompt', () => group.send());

  await Then('it was sent as the user wrote it', () => expect(model.requests.at(-1).prompt).toMatch(/^Be brief\.[^]*The locket opens the crypt\./));
  await And('only that member and the speaker hear the reply', async () => expect((await group.last()).heard_by).toEqual(both));
  await And('the chat shows it', () => expect(group.tag).toBeVisible());
});

scenario('counting the tokens of an edited prompt does not make its reply public', async ({ page }) => {
  const group = await Given('a message everybody heard', () => groupWithASecret(page));
  await And('its words in a prompt the user edits', async () => {
    await group.openPrompt();
    await group.edit();
  });
  const both = await And('the message made private in another tab', () => group.makePrivate(group.speaker));
  await And('the tokens counted after that', async () => {
    const count = group.dialog.getByRole('button', { name: 'Count exactly' });
    await count.click();
    await expect(count).toHaveCount(0);
    await expect(group.dialog.getByRole('textbox')).toHaveValue(new RegExp(SECRET));
  });

  await When('the user sends the edited prompt', () => group.send());

  await Then('only that member and the speaker hear the reply', async () => expect((await group.last()).heard_by).toEqual(both));
});

scenario('a reply from a prompt opened after a message was made private is for everybody', async ({ page }) => {
  const group = await Given('a message everybody heard', () => groupWithASecret(page));
  await And('it is made private', () => group.makePrivate(group.speaker));
  await And('a prompt the user edits after that', async () => {
    await group.openPrompt();
    await group.edit();
    await expect(group.dialog.getByRole('textbox')).not.toHaveValue(new RegExp(SECRET));
  });

  await When('the user sends the edited prompt', () => group.send());

  await Then('everybody hears the reply', async () => expect((await group.last()).heard_by ?? []).toEqual([]));
});

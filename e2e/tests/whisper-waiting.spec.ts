// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #1252: a reply that waits can already have the words of a message.
// When the user makes that message private, the reply is not for the others.

import { type Page, expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch } from '../lib/server.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

const SECRET = 'The locket opens the crypt.';
const ROLL = 'To the crypt! <tool_call>{"name":"roll_dice","arguments":{"dice":"1d6"}}</tool_call>';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('whisper-waiting', { cards: 3, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Aye.', delayMs: 5 });
  await env.api.addConnection(model.url);
  await env.api.post('/api/settings', { changes: [{ scope: 'user', key: 'tool.roll_dice', value: 'ask', base_rev: 0 }] });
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
  await env.api.post(`/api/chats/${chat}/messages`, { text: SECRET });
  const view = () => env.api.get<any>(`/api/chats/${chat}`);
  const { title, members } = await view();
  const [hears, speaker] = members as any[];
  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: title }).first().click();
  const secret = page.locator('article').filter({ hasText: SECRET });
  await expect(secret).toBeVisible();
  return {
    chat,
    speaker: speaker.character_id as number,
    both: [hears.character_id, speaker.character_id].sort((a: number, b: number) => a - b),
    tag: page.locator('article').last().getByRole('button', { name: /^Only .+, .+ hear this$/ }),
    last: async () => (await view()).messages.at(-1),
    async makePrivate() {
      await secret.getByRole('button', { name: 'Message actions' }).click();
      await secret.getByRole('button', { name: 'Who hears this' }).click();
      await secret.getByRole('group', { name: 'Heard by' }).getByRole('button', { name: hears.name, exact: true }).click();
      await secret.getByRole('button', { name: 'Save' }).click();
      await expect(secret.getByRole('button', { name: `Only ${hears.name} hears this` })).toBeVisible();
    },
  };
}

scenario('a reply from an edited prompt is not for those a message was hidden from', async ({ page }) => {
  const group = await Given('a message everybody heard', () => groupWithASecret(page));
  await And('a connection busy with another chat', async () => {
    model.setDelay(200);
    model.setReplies([Array(300).fill('so').join(' ')]);
    const ids = (await env.api.get<any>('/api/characters')).characters.map((c: any) => c.id) as number[];
    const { chat_id: other } = await env.api.post('/api/chats/group', { character_ids: ids.slice(0, 2) });
    const before = model.requests.length;
    await env.api.post(`/api/chats/${other}/generate`, { kind: 'new' });
    await expect.poll(() => model.requests.length).toBeGreaterThan(before);
  });
  await And('a reply waiting with a prompt the user edited', async () => {
    const path = `/api/chats/${group.chat}`;
    const { prompt } = await env.api.post<any>(`${path}/prompt`, { kind: 'new', target: group.speaker });
    expect(prompt).toContain(SECRET);
    await env.api.post(`${path}/generate`, { kind: 'new', target: group.speaker, prompt: `Be brief.\n${prompt}` });
    expect((await group.last()).status).toBe('queued');
  });

  await When('the user lets only one other member hear the message', () => group.makePrivate());
  await And('the connection is free again', async () => {
    expect((await group.last()).status).toBe('queued');
    model.setDelay(5);
    await expect.poll(async () => (await group.last()).status).toBe('complete');
  });

  await Then('the prompt was sent as the user wrote it', () => expect(model.requests.at(-1).prompt).toContain(SECRET));
  await And('only that member and the speaker hear the reply', async () => expect((await group.last()).heard_by).toEqual(group.both));
  await And('the chat shows it', () => expect(group.tag).toBeVisible());
});

scenario('a reply that asked about a tool is not for those a message was hidden from', async ({ page }) => {
  const group = await Given('a message everybody heard', () => groupWithASecret(page));
  await And('a reply that repeats it and asks to use a tool', async () => {
    model.setReplies([ROLL]);
    await env.api.post(`/api/chats/${group.chat}/generate`, { kind: 'new', target: group.speaker });
    await expect(page.getByRole('button', { name: 'Allow', exact: true })).toBeVisible();
  });

  await When('the user lets only one other member hear the message', () => group.makePrivate());
  await And('the user allows the tool', async () => {
    await page.getByRole('button', { name: 'Allow', exact: true }).click();
    await expect.poll(async () => (await group.last()).status).toBe('complete');
  });

  await Then('only that member and the speaker hear the reply', async () => {
    const reply = await group.last();
    expect(JSON.stringify(reply.parts)).toContain('To the crypt!');
    expect(reply.heard_by).toEqual(group.both);
  });
  await And('the chat shows it', () => expect(group.tag).toBeVisible());
});

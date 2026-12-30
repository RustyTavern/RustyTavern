// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #504: a group member set to know only what they were there for gets
// a prompt without the messages from before they joined, and the prompt
// inspector says what was left out.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';
import { choose } from '../lib/select.ts';
import { type FakeModel, startFakeModel } from '../fake-model.mjs';

let env: Env;
let model: FakeModel;

test.beforeAll(async () => {
  env = await seededServer('group-knowledge', { cards: 3, chats: 0, quickReplies: false });
  model = await startFakeModel({ kind: 'kobold', reply: 'Aye.', delayMs: 5 });
  await env.api.addConnection(model.url);
});

test.afterAll(async () => {
  await env?.server.stop();
  await model?.close();
  cleanScratch();
});

test('a late joiner only knows what they were there for', async ({ page }) => {
  const chars = (await env.api.get<any>('/api/characters')).characters as any[];
  const [a, b, c] = chars.map((x) => x.id);
  const created = await env.api.post('/api/chats/group', { character_ids: [a, b] });
  const chatId = created.chat_id;
  const map = await env.api.post(`/api/chats/${chatId}/messages`, { text: 'The map is under the floor.' });
  const rev = async () => (await env.api.get<any>(`/api/chats/${chatId}`)).rev;
  await env.api.post(`/api/chats/${chatId}/members`, { character_id: c, base_rev: await rev() });
  // Only the newcomer can be picked, so the preview is theirs.
  for (const id of [a, b]) {
    await env.api.post(`/api/chats/${chatId}/members/update`, { character_id: id, muted: true, base_rev: await rev() });
  }
  await env.api.post(`/api/chats/${chatId}/messages`, { text: 'Welcome aboard.' });
  const view = await env.api.get<any>(`/api/chats/${chatId}`);
  const newcomer = view.members.find((m: any) => m.character_id === c);
  expect(newcomer.history).toBe('all');

  await page.goto(env.server.url);
  await page.locator('.list .row').filter({ hasText: view.title }).click();
  await expect(page.getByRole('textbox', { name: 'Message' })).toBeVisible();

  await page.getByRole('button', { name: 'Characters in this chat' }).click();
  const knows = page.getByTestId(`knows-${c}`);
  await choose(knows, 'Only what they were there for');
  await expect(knows).toContainText('Only what they were there for');
  await expect.poll(async () => (await env.api.get<any>(`/api/chats/${chatId}`)).members.find((m: any) => m.character_id === c).history).toBe('present');
  await page.getByRole('dialog').getByRole('button', { name: 'Close' }).click();

  await page.getByRole('button', { name: 'More actions' }).click();
  await page.getByRole('menuitem', { name: /See and edit the prompt/ }).click();
  const dialog = page.getByRole('dialog');
  // Two greetings and the message about the map came before they joined.
  await expect(dialog.getByText(`${newcomer.name} was not in the chat for 3 messages, so they are left out.`)).toBeVisible();

  const preview = await env.api.post<any>(`/api/chats/${chatId}/prompt`, { kind: 'new', target: c });
  expect(preview.prompt).not.toContain('under the floor');
  expect(preview.prompt).toContain('Welcome aboard.');

  // Hiding what a summary covers does not make it known to them (#851).
  await env.api.post(`/api/chats/${chatId}/summary`, {
    base_rev: 0,
    content: 'They hid a map.',
    last_message_id: map.message.id,
  });
  for (const m of view.messages.filter((m: any) => m.id <= map.message.id)) {
    await env.api.post(`/api/messages/${m.id}/edit`, { base_rev: m.rev, hidden: true });
  }
  const prompt = async (target: number) =>
    (await env.api.post<any>(`/api/chats/${chatId}/prompt`, { kind: 'new', target })).prompt;
  expect(await prompt(c)).not.toContain('They hid a map.');
  expect(await prompt(a)).toContain('They hid a map.');

  // Nor does deleting it (#1029).
  const now = (await env.api.get<any>(`/api/chats/${chatId}`)).messages;
  await env.api.post(`/api/chats/${chatId}/messages/delete`, {
    items: now.filter((m: any) => m.id <= map.message.id).map((m: any) => ({ id: m.id, base_rev: m.rev })),
  });
  expect(await prompt(c)).not.toContain('They hid a map.');
  expect(await prompt(a)).toContain('They hid a map.');

  // Nor does saving a summary again after the last message it tells of was
  // deleted (#1063).
  const member = async (path: string, body: object) =>
    env.api.post(`/api/chats/${chatId}/members${path}`, { character_id: c, ...body, base_rev: await rev() });
  await member('/remove', {});
  const gap = await env.api.post(`/api/chats/${chatId}/messages`, { text: 'The key is in the bell.' });
  await member('', {});
  await member('/update', { history: 'summary' });
  const summary = { content: 'They hid a key.', last_message_id: gap.message.id };
  const first = await env.api.post<any>(`/api/chats/${chatId}/summary`, { base_rev: 1, ...summary });
  const last = (await env.api.get<any>(`/api/chats/${chatId}`)).messages.find((m: any) => m.id === gap.message.id);
  await env.api.post(`/api/chats/${chatId}/messages/delete`, { items: [{ id: last.id, base_rev: last.rev }] });
  await env.api.post(`/api/chats/${chatId}/summary`, { base_rev: first.rev, ...summary });
  await env.api.post(`/api/chats/${chatId}/messages`, { text: 'Dawn.' });
  expect(await prompt(c)).not.toContain('They hid a key.');
  expect(await prompt(a)).toContain('They hid a key.');
});

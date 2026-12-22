// SPDX-License-Identifier: AGPL-3.0-or-later

// Issue #503: copying a group chat, whole or from a message, keeps a member
// who left gone.

import { expect, test } from '@playwright/test';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { cleanScratch } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('group-duplicate', { cards: 2, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

test('a copy keeps a member who left gone', async () => {
  const chars = (await env.api.get<any>('/api/characters')).characters as any[];
  const [a, b] = chars.map((c) => c.id);
  const created = await env.api.post('/api/chats/group', { character_ids: [a, b] });
  const chatId = created.chat_id;
  await env.api.post(`/api/chats/${chatId}/messages`, { text: 'first' });
  const second = await env.api.post(`/api/chats/${chatId}/messages`, { text: 'second' });
  const view = await env.api.get<any>(`/api/chats/${chatId}`);
  await env.api.post(`/api/chats/${chatId}/members/remove`, { character_id: b, base_rev: view.rev });

  const whole = await env.api.post(`/api/chats/${chatId}/duplicate`, {});
  const fromHere = await env.api.post(`/api/chats/${chatId}/duplicate`, { upto: second.message.id });

  for (const copy of [whole, fromHere]) {
    const v = await env.api.get<any>(`/api/chats/${copy.chat_id}`);
    const gone = v.members.find((m: any) => m.character_id === b);
    expect(gone.left_at_message_id).not.toBeNull();
    const ids = v.messages.map((m: any) => m.id);
    expect(ids).toContain(gone.left_at_message_id);
    expect(v.members.find((m: any) => m.character_id === a).left_at_message_id).toBeNull();
  }
});

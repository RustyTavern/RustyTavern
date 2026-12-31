// SPDX-License-Identifier: AGPL-3.0-or-later

// A message sent again after its answer was lost (core rules 2 and 5). Also
// the example of a scenario in docs/development.md, "Test first".

import { expect, test } from '@playwright/test';
import { opId } from '../lib/api.ts';
import { type Env, seededServer } from '../lib/fixtures.ts';
import { And, Given, scenario, Then, When } from '../lib/scenario.ts';
import { cleanScratch, startServer } from '../lib/server.ts';

let env: Env;

test.beforeAll(async () => {
  env = await seededServer('retried-message', { cards: 1, chats: 0, quickReplies: false });
});

test.afterAll(async () => {
  await env?.server.stop();
  cleanScratch();
});

scenario('a message sent again after a crash is stored once', async () => {
  const text = 'Are you still there?';
  const message = { op_id: opId(), text };
  const { chat, answer } = await Given('a message whose answer never reached the phone', async () => {
    const character = (await env.api.get('/api/characters')).characters[0].id;
    const { chat_id } = await env.api.post('/api/chats', { character_id: character });
    return { chat: chat_id, answer: await env.api.post(`/api/chats/${chat_id}/messages`, message) };
  });
  await And('a server that was killed right after', async () => {
    await env.server.stop('SIGKILL');
    env.server = await startServer({ dataDir: env.dataDir });
    env.api.base = env.server.url;
  });

  const second = await When('the phone sends the same message again', () => env.api.post(`/api/chats/${chat}/messages`, message));

  await Then('the chat has it once', async () => {
    const { messages } = await env.api.get(`/api/chats/${chat}`);
    expect(messages.filter((m: any) => m.parts[0].content === text)).toHaveLength(1);
  });
  await And('the phone gets the first answer, marked as a repeat', () => expect(second).toEqual({ ...answer, replayed: true }));
});

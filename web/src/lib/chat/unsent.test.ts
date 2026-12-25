// SPDX-License-Identifier: AGPL-3.0-or-later
import 'fake-indexeddb/auto';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { http } from '../api/http';
import type { Message } from '../api/types';
import { registry } from '../ext/registry.svelte';
import { outbox } from '../sync/outbox';
import { queue } from './generation.svelte';
import { unsent } from './unsent.svelte';

let log: string[];
beforeEach(() => {
  log = [];
  let id = 0;
  vi.spyOn(http, 'post').mockImplementation(async () => ({ chat_rev: 1, message: { id: ++id, chat_id: 7, rev: 1, parts: [] } }) as any);
  vi.spyOn(queue, 'generate').mockImplementation(async () => (log.push('reply'), {}) as any);
  registry.sent = (m: Message) => log.push(`sent ${m.id}`);
  unsent.start((e) => {
    throw e;
  });
});
afterEach(() => {
  registry.sent = null;
  vi.restoreAllMocks();
});

const send = (op_id: string, more: object = {}, reply = true) =>
  outbox.send('chat:7', { path: '/api/chats/7/messages', body: { op_id, text: 'Hi', ...more }, label: 'Send message', reply });

test('extensions hear of every sent message before the reply is asked for (#774)', async () => {
  await Promise.all([send('a'), send('b')]);
  await vi.waitFor(() => expect(log).toContain('reply'));
  expect(log).toEqual(['sent 1', 'sent 2', 'reply']);
});

test('a message written as someone else is not one the user sent', async () => {
  await send('c', { send_as: 'narrator' }, false);
  await send('d', {}, false);
  await vi.waitFor(() => expect(log).toHaveLength(1));
  expect(log).toEqual(['sent 2']);
});

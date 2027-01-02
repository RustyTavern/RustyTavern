// SPDX-License-Identifier: AGPL-3.0-or-later

import { afterEach, expect, test } from 'vitest';
import type { Message } from '../api/types';
import { chatState, forgetChat } from '../chat/chat.svelte';
import { type Context, message } from './methods';

const TEXT = '{{char}} and {{user}}';
const say = (author_kind: string, author_name: string) =>
  ({ id: 7, chat_id: 1, rev: 1, author_kind, author_name, status: 'complete', hidden: false, parts: [{ kind: 'text', content: TEXT }] }) as unknown as Message;
const context = () => ({ seen: new Map() }) as unknown as Context;

afterEach(() => forgetChat(1));

test('a message has its text as people read it beside the stored one', () => {
  const chat = chatState(1);
  chat.userName = 'Rin';
  chat.members = [{ name: 'Ann', position: 0, left_at_message_id: null }] as unknown as typeof chat.members;
  expect(message(context(), say('character', 'Bo'))).toMatchObject({ text: TEXT, shown: 'Bo and Rin' });
  expect(message(context(), say('user', 'Rin'))).toMatchObject({ text: TEXT, shown: 'Ann and Rin' });
});

test('names that are not known leave the stored text, not holes', () => {
  expect(message(context(), say('user', 'Rin')).shown).toBe(TEXT);
  chatState(1);
  expect(message(context(), say('user', 'Rin')).shown).toBe(TEXT);
});

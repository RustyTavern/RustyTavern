// SPDX-License-Identifier: AGPL-3.0-or-later
// Pieces of thinking and of the reply arrive on the same stream and must land
// in their own block (CHAT-08).
import 'fake-indexeddb/auto';
import { afterEach, expect, it, vi } from 'vitest';
import { http } from '../api/http';
import type { GenerationText, Message } from '../api/types';
import { ChatState, reasoningOf, textOf } from './chat.svelte';
import { progressText } from './generation.svelte';

const reply = (parts: Message['parts']): Message =>
  ({ id: 7, parent_id: null, author_kind: 'character', status: 'streaming', active_swipe: 0, swipe_count: 1, parts, rev: 1 }) as unknown as Message;

const piece = (kind: GenerationText['kind'], offset: number, text: string): GenerationText => ({ id: 1, chat_id: 1, message_id: 7, swipe_index: 0, kind, offset, text });

function open(parts: Message['parts']) {
  const chat = new ChatState(1);
  chat.messages = [reply(parts)];
  return chat;
}

afterEach(() => vi.restoreAllMocks());

it('puts thinking and reply text in their own blocks', () => {
  const get = vi.spyOn(http, 'get');
  const chat = open([{ kind: 'text', content: '' }]);
  chat.applyText(piece('reasoning', 0, 'Zoë '));
  chat.applyText(piece('reasoning', 5, 'waits.'));
  chat.applyText(piece('text', 0, 'Hi'));
  chat.applyText(piece('text', 2, ' Rin'));
  expect(reasoningOf(chat.messages[0]!)).toBe('Zoë waits.');
  expect(textOf(chat.messages[0]!)).toBe('Hi Rin');
  expect(get).not.toHaveBeenCalled();
});

it('fetches the message again when a piece of thinking was missed', async () => {
  const stored = reply([{ kind: 'reasoning', content: 'One two three' }, { kind: 'text', content: '' }]);
  vi.spyOn(http, 'get').mockResolvedValue(stored as never);
  const chat = open([{ kind: 'text', content: '' }]);
  chat.applyText(piece('reasoning', 8, 'three'));
  await vi.waitFor(() => expect(reasoningOf(chat.messages[0]!)).toBe('One two three'));
});

it('says where a job stands, and gives no time when there is no estimate', () => {
  const at = (queue_position: number, wait_seconds: number) => progressText({ queue_position, wait_seconds, loading: null });
  expect(at(1, 0)).toEqual({ place: '1 request is ahead of this one at the service.', time: null });
  expect(at(4, 59).time).toBe('Less than a minute left.');
  expect(at(4, 61)).toEqual({ place: '4 requests are ahead of this one at the service.', time: 'About 2 minutes left.' });
  expect(at(0, 5).place).toBe('The service is writing this now.');
  expect(progressText({ queue_position: 0, wait_seconds: 0, loading: 'big.gguf' })).toEqual({ place: 'Loading model big.gguf…', time: null });
});

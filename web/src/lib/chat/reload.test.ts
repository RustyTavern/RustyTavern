// SPDX-License-Identifier: AGPL-3.0-or-later
// Answers and sync events reach the page in any order. Whichever comes last,
// no message may drop out of an open chat (#621, #623).
import 'fake-indexeddb/auto';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { http } from '../api/http';
import type { Changed, ChatEventPayload, ChatView, Message } from '../api/types';
import { outbox } from '../sync/outbox';
import { ChatState } from './chat.svelte';

const msg = (id: number, parent_id: number | null, text = `m${id}`, rev = 1): Message =>
  ({
    id, chat_id: 1, parent_id, author_kind: 'character', author_id: null, author_name: 'Ann', hidden: false,
    status: 'complete', active_swipe: 0, swipe_count: 1, parts: [{ kind: 'text', content: text }], rev, created_at: 0,
  }) as unknown as Message;

const view = (rev: number, messages: Message[], has_more = false): ChatView =>
  ({ title: 't', rev, head_message_id: messages.at(-1)?.id ?? null, members: [], kind: 'solo', has_more, messages }) as unknown as ChatView;

const added = (m: Message): ChatEventPayload => ({ chat_id: 1, head: m.id, op: 'message_added', message: m });

const ids = (c: ChatState) => c.messages.map((m) => m.id);

/** Holds every GET until the test answers it, oldest first. */
function heldGets() {
  const waiting: ((v: unknown) => void)[] = [];
  const get = vi.spyOn(http, 'get').mockImplementation((() => new Promise((r) => waiting.push(r))) as never);
  return { get, answer: (v: unknown) => waiting.shift()!(v) };
}

async function loaded(gets: ReturnType<typeof heldGets>, v: ChatView): Promise<ChatState> {
  const c = new ChatState(1);
  const done = c.reload();
  gets.answer(v);
  await done;
  return c;
}

afterEach(() => vi.restoreAllMocks());

describe('an open chat', () => {
  it('fetches again when an event overtook the reload', async () => {
    const gets = heldGets();
    const c = await loaded(gets, view(5, [msg(10, null)]));

    const again = c.reload();
    c.applyEvent(added(msg(11, 10)), 6);
    gets.answer(view(5, [msg(10, null)]));
    await vi.waitFor(() => expect(gets.get).toHaveBeenCalledTimes(3));
    expect(ids(c)).toEqual([10, 11]);

    gets.answer(view(6, [msg(10, null), msg(11, 10)]));
    await again;
    expect(ids(c)).toEqual([10, 11]);
    expect(c.rev).toBe(6);
  });

  it('takes an older revision when no event came in between, as after restoring a backup', async () => {
    const gets = heldGets();
    const c = await loaded(gets, view(5, [msg(10, null)]));
    const again = c.reload();
    gets.answer(view(3, [msg(9, null)]));
    await again;
    expect(ids(c)).toEqual([9]);
    expect(c.rev).toBe(3);
  });

  it('still takes the event for a message that loading older ones already counted', async () => {
    const gets = heldGets();
    const c = await loaded(gets, view(5, [msg(10, 9)], true));
    const older = c.loadOlder();
    // The server read this after message 11 was added at revision 6.
    gets.answer({ ...view(6, [msg(9, null)]), head_message_id: 11 });
    await older;
    c.applyEvent(added(msg(11, 10)), 6);
    expect(ids(c)).toEqual([9, 10, 11]);
  });

  it('drops older messages asked for before the path was replaced', async () => {
    const gets = heldGets();
    const c = await loaded(gets, view(5, [msg(10, 9)], true));
    const again = c.reload();
    const older = c.loadOlder();
    gets.answer(view(6, [msg(20, 19)], true));
    await again;
    gets.answer(view(5, [msg(9, null)]));
    await older;
    expect(ids(c)).toEqual([20]);
    expect(c.hasMore).toBe(true);
  });

  it('still takes the event for a message added just before its own edit', async () => {
    const gets = heldGets();
    const c = await loaded(gets, view(5, [msg(10, null)]));
    const edited = msg(10, null, 'edited', 2);
    vi.spyOn(outbox, 'send').mockResolvedValue({ chat_rev: 7, message: edited } satisfies Changed as never);
    await c.edit(c.messages[0]!, 'edited');
    c.applyEvent(added(msg(11, 10)), 6);
    c.applyEvent({ chat_id: 1, head: 11, op: 'message_changed', message: edited }, 7);
    expect(ids(c)).toEqual([10, 11]);
    expect(c.rev).toBe(7);
  });
});

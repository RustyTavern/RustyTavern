// SPDX-License-Identifier: AGPL-3.0-or-later
// Answers and sync events reach the page in any order. Whichever comes last,
// no message may drop out of an open chat (#621, #623).
import 'fake-indexeddb/auto';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { http } from '../api/http';
import type { Changed, ChatEventPayload, ChatView, Message } from '../api/types';
import { outbox } from '../sync/outbox';
import { ChatState, onNamesChange } from './chat.svelte';

const msg = (id: number, parent_id: number | null, text = `m${id}`, rev = 1): Message =>
  ({
    id, chat_id: 1, parent_id, author_kind: 'character', author_id: null, author_name: 'Ann', hidden: false,
    status: 'complete', active_swipe: 0, swipe_count: 1, parts: [{ kind: 'text', content: text }], rev, created_at: 0,
  }) as unknown as Message;

const view = (rev: number, messages: Message[], has_more = false): ChatView =>
  ({ title: 't', rev, head_message_id: messages.at(-1)?.id ?? null, members: [], kind: 'solo', has_more, messages }) as unknown as ChatView;

const added = (m: Message): ChatEventPayload => ({ chat_id: 1, head: m.id, op: 'message_added', message: m });

const ids = (c: ChatState) => c.messages.map((m) => m.id);

/** Holds every GET until the test answers it, oldest first. Those for a message's number are apart. */
function heldGets() {
  const waiting: ((v: unknown) => void)[] = [];
  const numbers: ((v: unknown) => void)[] = [];
  const get = vi.spyOn(http, 'get').mockImplementation(((path: string) => new Promise((r) => (path.endsWith('/number') ? numbers : waiting).push(r))) as never);
  return { get, answer: (v: unknown) => waiting.shift()!(v), number: (number: number) => numbers.shift()!({ number }) };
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

describe('the numbers of messages', () => {
  const tick = () => new Promise((r) => setTimeout(r));

  it('are right when older messages come before the count does', async () => {
    const gets = heldGets();
    const c = await loaded(gets, view(5, [msg(12, 11)], true));
    expect(c.earlier).toBeNull();
    const older = c.loadOlder();
    gets.answer(view(5, [msg(10, 9), msg(11, 10)], true));
    await older;
    gets.number(4);
    await tick();
    expect(c.earlier).toBe(1);
    expect(await c.count()).toBe(4);
  });

  it('start again when the path is replaced', async () => {
    const gets = heldGets();
    const c = await loaded(gets, view(5, [msg(12, 11)], true));
    const again = c.reload();
    gets.answer(view(6, [msg(20, 19)], true));
    await again;
    gets.number(12);
    await tick();
    expect(c.earlier).toBeNull();
    gets.number(3);
    await tick();
    expect(c.earlier).toBe(2);
  });

  it('load only the messages that are asked for', async () => {
    const gets = heldGets();
    const c = await loaded(gets, view(5, [msg(13, 12)], true));
    gets.number(4);
    await tick();
    expect((await c.numbered(4, 4)).map((m) => m.id)).toEqual([13]);
    // The list asks for the same page while it is on its way.
    const scrolled = c.loadOlder();
    const picked = c.numbered(3, 9);
    gets.answer(view(5, [msg(12, 11)], true));
    expect((await picked).map((m) => m.id)).toEqual([12, 13]);
    expect(await scrolled).toBe(true);
    expect(c.earlier).toBe(2);
  });

  it('refuse to guess when older messages do not load', async () => {
    const gets = heldGets();
    const c = await loaded(gets, view(5, [msg(13, 12)], true));
    gets.get.mockRejectedValue(new Error('offline'));
    await expect(c.numbered(1, 1)).rejects.toThrow('could not be loaded');
  });
});

describe('the names in a chat', () => {
  const named = (user_name: string) => ({ ...view(1, []), user_name });

  it('are there for everyone who waited for the first load', async () => {
    const gets = heldGets();
    const c = new ChatState(1);
    void c.reload();
    const waited = c.ensureLoaded().then(() => c.userName);
    gets.answer(named('Rin'));
    expect(await waited).toBe('Rin');
    expect(gets.get).toHaveBeenCalledTimes(1);
  });

  it('are told when they change, and when they come after a load that failed', async () => {
    const told: number[] = [];
    onNamesChange((id) => told.push(id));
    const get = vi.spyOn(http, 'get');
    const c = new ChatState(1);
    get.mockResolvedValue(named('Rin'));
    await c.reload();
    await c.reload();
    expect(told).toEqual([]);
    get.mockResolvedValue({ name: 'Robin' });
    await c.refreshUserName();
    expect(told).toEqual([1]);

    const late = new ChatState(2);
    get.mockRejectedValueOnce(new Error('offline'));
    await late.reload();
    get.mockResolvedValue(named('Rin'));
    await late.reload();
    expect(told).toEqual([1, 2]);
  });
});

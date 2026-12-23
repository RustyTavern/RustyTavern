// SPDX-License-Identifier: AGPL-3.0-or-later
// Messages on a device the server cannot be reached from (SYS-07). Two Outbox
// objects on one database stand in for a reload or a second tab.
import 'fake-indexeddb/auto';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, NetworkError, http } from '../api/http';
import * as idb from '../idb';
import { Outbox, type OutgoingOp, type Settled } from './outbox';

type Answer = (path: string, body: OutgoingOp['body'], signal?: AbortSignal) => unknown;
let answer: Answer;
let calls: { path: string; body: OutgoingOp['body'] }[];

const offline: Answer = () => {
  throw new NetworkError('offline');
};
/** A server that applies each op_id once, like rt-store's `once`. */
function server() {
  const stored = new Map<string, { id: number; text: string }>();
  const post: Answer = (path, body) => {
    const edit = /messages\/(\d+)\/edit$/.exec(path);
    if (edit) {
      const m = [...stored.values()].find((x) => x.id === Number(edit[1]))!;
      m.text = String(body.text);
      return { chat_rev: 9, message: { id: m.id, rev: 2, parts: [{ kind: 'text', content: m.text }] } };
    }
    const had = stored.get(body.op_id);
    const m = had ?? { id: stored.size + 1, text: String(body.text) };
    stored.set(body.op_id, m);
    return { chat_rev: m.id, message: { id: m.id, rev: 1, parts: [{ kind: 'text', content: m.text }] }, ...(had ? { replayed: true } : {}) };
  };
  return { post, texts: () => [...stored.values()].map((m) => m.text) };
}
const refuse: Answer = () => {
  throw new ApiError(404, { error: 'not_found', message: 'Chat 1 was not found.', outcome: 'not_applied', details: { what: 'Chat 1' } });
};

const message = (op_id: string, text: string) => ({ path: '/api/chats/1/messages', body: { op_id, text }, label: 'Send message', reply: true, chat_title: 'Ann' });
const say = (o: Outbox, op_id: string, text: string) => {
  const p = o.send('chat:1', message(op_id, text));
  p.catch(() => undefined);
  return p;
};
const texts = (o: Outbox) => o.messages().map((m) => m.text);
const tried = (o: Outbox) => vi.waitFor(() => expect(o.messages().some((m) => m.waiting)).toBe(true));

beforeEach(async () => {
  for (const [k] of await idb.all('ops')) await idb.del('ops', k);
  await idb.del('meta', 'user');
  calls = [];
  answer = offline;
  vi.spyOn(http, 'post').mockImplementation((async (path: string, body: OutgoingOp['body'], opts?: { signal?: AbortSignal }) => {
    calls.push({ path, body: structuredClone(body) });
    return answer(path, body, opts?.signal);
  }) as never);
});
afterEach(() => vi.restoreAllMocks());

describe('messages waiting to be sent', () => {
  it('survive a reload and go out in the order typed, each once', async () => {
    const before = new Outbox({ now: () => 5 });
    void say(before, 'op-a', 'one');
    void say(before, 'op-b', 'two');
    void say(before, 'op-c', 'three');
    await tried(before);
    const s = server();
    const after = new Outbox();
    await vi.waitFor(() => expect(texts(after)).toEqual(['one', 'two', 'three']));
    answer = s.post;
    after.wake();
    await vi.waitFor(() => expect(after.length).toBe(0));
    // The first page comes back to life with the same queue.
    before.wake();
    await vi.waitFor(() => expect(before.length).toBe(0));
    expect(s.texts()).toEqual(['one', 'two', 'three']);
    expect(await idb.all('ops')).toEqual([]);
  });

  it('are delivered by one tab only, so one reply is asked for', async () => {
    const a = new Outbox();
    void say(a, 'op-a', 'one');
    await tried(a);
    const b = new Outbox();
    await tried(b);
    const mine: boolean[] = [];
    for (const o of [a, b]) o.onSettled((x: Settled) => mine.push(x.mine));
    answer = server().post;
    a.wake();
    b.wake();
    await vi.waitFor(() => expect(a.length + b.length).toBe(0));
    expect(mine.filter(Boolean)).toHaveLength(1);
  });

  it('can be edited, and only the new text is sent', async () => {
    const o = new Outbox();
    void say(o, 'op-a', 'one');
    void say(o, 'op-b', 'two');
    await tried(o);
    const s = server();
    expect(await o.hold('op-a')).toBe(true);
    answer = s.post;
    o.wake();
    await new Promise((r) => setTimeout(r, 20));
    // Nothing typed later overtakes the one being edited.
    expect(s.texts()).toEqual([]);
    expect(await o.revise('op-a', 'one, changed')).toBe(true);
    await vi.waitFor(() => expect(o.length).toBe(0));
    expect(s.texts()).toEqual(['one, changed', 'two']);
    expect(calls.some((c) => c.path.endsWith('/edit'))).toBe(false);
  });

  it('get the new text when an earlier try had reached the server after all', async () => {
    const o = new Outbox();
    const s = server();
    answer = (path, body) => {
      s.post(path, body);
      throw new NetworkError('answer lost');
    };
    const sent = say(o, 'op-a', 'one');
    await tried(o);
    await o.hold('op-a');
    answer = s.post;
    await o.revise('op-a', 'one, changed');
    await sent;
    await vi.waitFor(() => expect(o.length).toBe(0));
    expect(s.texts()).toEqual(['one, changed']);
  });

  it('can be removed, also while another tab has them queued', async () => {
    const a = new Outbox();
    void say(a, 'op-a', 'one');
    void say(a, 'op-b', 'two');
    await tried(a);
    const b = new Outbox();
    await tried(b);
    expect(await b.discard('op-a')).toBe(true);
    const s = server();
    answer = s.post;
    a.wake();
    b.wake();
    await vi.waitFor(() => expect(a.length + b.length).toBe(0));
    expect(s.texts()).toEqual(['two']);
    expect(texts(new Outbox())).toEqual([]);
  });

  it('take over an edit made in another tab', async () => {
    const a = new Outbox();
    void say(a, 'op-a', 'one');
    await tried(a);
    const b = new Outbox();
    await tried(b);
    await b.revise('op-a', 'from b');
    const s = server();
    answer = s.post;
    a.wake();
    await vi.waitFor(() => expect(a.length).toBe(0));
    expect(s.texts()).toEqual(['from b']);
  });

  it('are kept with the reason when refused, over a reload, and can be sent again', async () => {
    const o = new Outbox();
    answer = refuse;
    await expect(say(o, 'op-a', 'one')).rejects.toThrow();
    expect(o.messages()).toMatchObject([{ text: 'one', refused: expect.stringContaining('trash') }]);
    const again = new Outbox();
    await vi.waitFor(() => expect(texts(again)).toEqual(['one']));
    calls = [];
    again.wake();
    await new Promise((r) => setTimeout(r, 20));
    expect(calls).toEqual([]);
    const s = server();
    answer = s.post;
    await again.retry('op-a');
    await vi.waitFor(() => expect(again.length).toBe(0));
    expect(s.texts()).toEqual(['one']);
  });

  it('keep an edit the server refuses, as a message of its own', async () => {
    const o = new Outbox();
    const s = server();
    answer = (path, body) => {
      s.post(path, body);
      throw new NetworkError('answer lost');
    };
    void say(o, 'op-a', 'one');
    await tried(o);
    await o.hold('op-a');
    answer = (path, body) => (path.endsWith('/edit') ? refuse(path, body) : s.post(path, body));
    await o.revise('op-a', 'one, changed');
    await vi.waitFor(() => expect(o.messages()).toMatchObject([{ text: 'one, changed', refused: expect.any(String) }]));
    expect(o.messages()[0]!.op_id).not.toBe('op-a');
    await vi.waitFor(async () => expect((await idb.all('ops')).map(([k]) => k)).toEqual([o.messages()[0]!.op_id]));
  });

  it('stop a request that hangs when they are removed', async () => {
    const o = new Outbox();
    answer = (_p, _b, signal) => new Promise((_, fail) => signal!.addEventListener('abort', () => fail(new DOMException('x', 'AbortError'))));
    void say(o, 'op-a', 'one');
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    expect(await o.discard('op-a')).toBe(true);
    expect(o.length).toBe(0);
  });

  it('are not taken as sent because a sign-in page answered', async () => {
    const o = new Outbox();
    answer = () => undefined;
    void say(o, 'op-a', 'one');
    await tried(o);
    expect(texts(o)).toEqual(['one']);
  });

  it('are neither shown to nor sent by another account on this browser', async () => {
    const o = new Outbox();
    await o.setUser(1);
    void say(o, 'op-a', 'one');
    await tried(o);
    await o.setUser(2);
    expect(o.length).toBe(0);
    await o.setUser(1);
    expect(texts(o)).toEqual(['one']);
  });
});

// SPDX-License-Identifier: AGPL-3.0-or-later
// The app's side of an island: what it is told, and how its changes are
// saved when another device changed the same thing.

import { beforeEach, expect, test, vi } from 'vitest';
import { ApiError, http } from '../api/http';
import type { ApiErrorBody, Extension, Generation, Message, StExtension } from '../api/types';
import { Island } from './island';
import { Stored } from './stored';

const conflict = (current: unknown = null) => new ApiError(409, { error: 'conflict', message: 'changed', current } as ApiErrorBody);

/** The server, as far as an island needs it. */
let routes: Record<string, (body: any) => unknown>;
let log: { path: string; body: any }[];
beforeEach(() => {
  log = [];
  routes = {};
  const serve = async (path: string, body?: unknown) => {
    log.push({ path, body });
    const route = routes[path.split('?')[0]!.replace('/api/ext/st-x', '')];
    if (!route) throw new Error(`no route ${path}`);
    return route(body);
  };
  vi.spyOn(http, 'get').mockImplementation(serve as any);
  vi.spyOn(http, 'post').mockImplementation(serve as any);
});

const msg = (id: number, extra: object = {}, more: Partial<Message> = {}): Message =>
  ({ id, chat_id: 5, parent_id: id > 1 ? id - 1 : null, rev: 1, author_kind: 'user', author_name: 'Ann', parts: [{ kind: 'text', content: `m${id}` }], hidden: false, created_at: 1, extra, ...more }) as unknown as Message;

function island(needs: string[], about: Partial<StExtension> = {}) {
  const told: [string, any][] = [];
  const run = vi.fn(async (): Promise<unknown> => null);
  const restart = vi.fn();
  const i = new Island({ id: 'st-x', name: 'X', needs } as unknown as Extension, { key: 'X', interceptor: null, ...about } as unknown as StExtension, (e, d) => told.push([e, structuredClone(d)]), run, restart);
  i.live = i.started = true;
  routes['/chats/5/st'] ??= () => ({ metadata: { value: null, rev: 0 }, prompts: { value: null, rev: 0 } });
  routes['/api/chats/5/persona'] = () => ({ name: 'Ann' });
  return { i, told, run, restart };
}

test('without the right to read the chat it is told no message and no name', async () => {
  const { i, told } = island(['storage']);
  await i.open(5);
  i.onChat({ op: 'message_added', chat_id: 5, message: msg(1) } as any);
  expect(told).toHaveLength(1);
  expect(told[0]![1]).toMatchObject({ id: 5, names: null, messages: [] });
  expect(log.map((l) => l.path)).toEqual(['/api/ext/st-x/chats/5/st']);
  // The app fills the names in when it sends text out.
  expect(await i.fill('{{user}} rolls', 5)).toBe('Ann rolls');
});

test('of a message it is told its own key and not what others keep there', async () => {
  const { i, told } = island(['chat:read']);
  routes['/chats/5/history'] = () => ({ messages: [msg(1, { X: { a: 1 }, other: 'secret' })], prev: null });
  await i.open(5);
  expect(told[0]![1].messages).toEqual([{ id: 1, author: 'user', name: 'Ann', text: 'm1', hidden: false, createdAt: 1, data: { a: 1 } }]);
  i.onChat({ op: 'message_added', chat_id: 5, message: msg(2, { other: 'secret' }) } as any);
  i.onChat({ op: 'message_added', chat_id: 6, message: msg(3) } as any);
  expect(told[1]).toEqual(['message', expect.objectContaining({ id: 2, data: null })]);
  expect(told).toHaveLength(2);
  expect(JSON.stringify(told)).not.toContain('secret');
});

test('older pages come first and none twice', async () => {
  const { i, told } = island(['chat:read']);
  const pages = [
    { messages: [msg(3), msg(4)], prev: 2 },
    { messages: [msg(1), msg(2)], prev: null },
  ];
  routes['/chats/5/history'] = () => pages.shift();
  await i.open(5);
  expect(told[0]![1].messages.map((m: any) => m.id)).toEqual([1, 2, 3, 4]);
  expect(log.filter((l) => l.path.includes('history'))[1]!.path).toContain('from=2');
});

test('data on a message is saved again when only its text changed, and not over other data', async () => {
  const { i } = island(['chat:read', 'message:data']);
  routes['/chats/5/history'] = () => ({ messages: [msg(1, { X: 1 })], prev: null });
  await i.open(5);
  const revs: number[] = [];
  let now = msg(1, { X: 1 }, { rev: 4 });
  routes['/messages/1/data'] = (b) => {
    revs.push(b.base_rev);
    if (b.base_rev !== now.rev) throw conflict(now);
    now = msg(1, { X: b.value }, { rev: now.rev + 1 });
    return { message: now };
  };
  await i.saveMessage(1, 2);
  expect(revs).toEqual([1, 4]);
  now = msg(1, { X: 'from the phone' }, { rev: 9 });
  await expect(i.saveMessage(1, 3)).rejects.toThrow();
  expect(revs).toEqual([1, 4, 5]);
  expect(i.state!.messages[0]!.data).toBe('from the phone');
  await expect(i.saveMessage(99, 1)).rejects.toMatchObject({ code: 'no_chat' });
});

test('settings changed on another device win, and it starts again', async () => {
  const { i, restart } = island(['storage']);
  routes['/state'] = () => {
    throw conflict();
  };
  await i.saveSettings({ a: 1 });
  expect(restart).toHaveBeenCalledOnce();
  i.settings.set({ a: 2 }, 3);
  await i.onStored({ key: 'settings', rev: 3 } as any);
  expect(restart).toHaveBeenCalledOnce();
  await i.onStored({ key: 'settings', rev: 4 } as any);
  expect(restart).toHaveBeenCalledTimes(2);
});

test('the answer of a request is found when its end comes first', async () => {
  const { i } = island(['generate']);
  const g = { id: 8, status: 'done', output: 'yes' } as Generation;
  routes['/generate'] = () => {
    i.jobEnded(g);
    return { id: 8 };
  };
  routes['/generations/8/used'] = () => ({});
  expect(await i.ask(1, null, {})).toBe('yes');
});

test('a request that is cancelled or left behind stops on the server', async () => {
  const { i } = island(['generate']);
  await i.open(5);
  routes['/generate'] = () => ({ id: 8 });
  const stop = vi.fn(() => {
    i.jobEnded({ id: 8, status: 'cancelled', error: null, output: '' } as Generation);
    return {};
  });
  routes['/generations/8/cancel'] = stop;
  routes['/generations/8/used'] = () => ({});
  const early = i.ask(1, null, {});
  i.cancel(1);
  await expect(early).rejects.toMatchObject({ code: 'cancelled' });
  const quiet = i.ask(2, 5, {});
  await vi.waitFor(() => expect(log.filter((l) => l.path.endsWith('/generate'))).toHaveLength(2));
  await i.open(null);
  await expect(quiet).rejects.toMatchObject({ code: 'cancelled' });
  expect(stop).toHaveBeenCalledTimes(2);
});

test('a reply does not wait long for an extension that hangs', async () => {
  const { i, run } = island(['prompt'], { interceptor: 'f' });
  await i.open(5);
  vi.useFakeTimers();
  run.mockReturnValue(new Promise(() => undefined));
  let went = false;
  void i.beforeReply({ chatId: 5, kind: 'new' } as any).then(() => (went = true));
  await vi.advanceTimersByTimeAsync(1900);
  expect(went).toBe(false);
  await vi.advanceTimersByTimeAsync(200);
  expect(went).toBe(true);
  vi.useRealTimers();
});

test('before a reply it hears of a message the user sent while the chat was read again', async () => {
  const { i, told, run } = island(['chat:read', 'prompt'], { interceptor: 'f' });
  const page = (...messages: Message[]) => ({ messages, prev: null });
  routes['/chats/5/history'] = () => page(msg(1));
  await i.open(5);
  // After a pause: message 2 came from another device, and 3 is the user's.
  // This read began before 3 was stored; the next one has it.
  let answer!: (p: unknown) => void;
  routes['/chats/5/history'] = () => new Promise((r) => (answer = r));
  void i.catchUp();
  await vi.waitFor(() => expect(answer).toBeDefined());
  let known: number[] = [];
  run.mockImplementation(async () => {
    known = i.state!.messages.map((m) => m.id);
    told.push(['run', null]);
    return null;
  });
  void i.sent(msg(3));
  const ready = i.beforeReply({ chatId: 5, kind: 'new' } as any);
  routes['/chats/5/history'] = () => page(msg(1), msg(2), msg(3));
  answer(page(msg(1), msg(2)));
  await ready;
  expect(known).toEqual([1, 2, 3]);
  const order = told.map(([e, d]) => d?.event ?? e);
  expect(order.indexOf('MESSAGE_SENT')).toBeGreaterThan(order.lastIndexOf('chat'));
  expect(order.indexOf('MESSAGE_SENT')).toBeLessThan(order.indexOf('run'));
});

test('a reply goes on when the extension stops while the chat is read', async () => {
  const { i } = island(['chat:read', 'prompt'], { interceptor: 'f' });
  let answer!: (p: unknown) => void;
  routes['/chats/5/history'] = () => new Promise((r) => (answer = r));
  void i.open(5);
  await vi.waitFor(() => expect(answer).toBeDefined());
  const ready = i.beforeReply({ chatId: 5, kind: 'new' } as any);
  i.end();
  answer({ messages: [msg(1)], prev: null });
  await ready;
});

test('Stored sends changes in turn, each on the revision before it, and skips what is there', async () => {
  const sent: [unknown, number][] = [];
  const s = new Stored(async (v, rev) => {
    sent.push([v, rev]);
    if (v === 'bad') throw new Error('x');
    return { rev: rev + 1 };
  });
  const bad = s.save('bad');
  void s.save('a');
  void s.save('a');
  await expect(bad).rejects.toThrow('x');
  await s.save('b');
  expect(sent).toEqual([['bad', 0], ['a', 0], ['b', 1]]);
  s.set('old', 1);
  expect([s.value, s.rev]).toEqual(['b', 2]);
});

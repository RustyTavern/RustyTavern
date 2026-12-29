// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, expect, it } from 'vitest';
import type { Generation, GenerationEvent, Message } from '../api/types';
import { queue } from './generation.svelte';
import { canFix, fixable, heldFix } from './grammar.svelte';
import { GrammarNotice } from './grammarNotice';

const reply = (over: object = {}) =>
  ({ id: 7, author_kind: 'character', status: 'complete', parts: [{ kind: 'text', content: 'helo' }], ...over }) as unknown as Message;

afterEach(() => (queue.items = []));

it('offers a finished reply with text that is not being fixed', () => {
  expect(canFix(reply())).toBe(true);
  expect(canFix(reply({ author_kind: 'user' }))).toBe(false);
  expect(canFix(reply({ status: 'streaming' }))).toBe(false);
  expect(canFix(reply({ parts: [{ kind: 'text', content: ' ' }] }))).toBe(false);
  queue.items = [{ id: 1, repair: { message_id: 7, changed: null, held: false } } as Generation];
  expect(canFix(reply())).toBe(false);
  expect(canFix(reply({ id: 8 }))).toBe(true);
});

function notice() {
  const said: [string, string][] = [];
  let left = 0;
  const n = new GrammarNotice((text, kind) => said.push([text, kind]), () => left > 0);
  const end = (status: string, changed: boolean | null, still = 0, error: string | null = null, op = 'finished', held = false) => {
    left = still;
    n.apply({ op, generation: { chat_id: 1, status, error, repair: { message_id: 7, changed, held } } } as unknown as GenerationEvent);
  };
  return { said, end, n };
}

it('says once how all of them went', () => {
  const { said, end } = notice();
  end('done', true, 3);
  end('done', true, 2);
  end('done', false, 1);
  expect(said).toEqual([]);
  end('error', null, 0, 'The message was left as it was. It was changed meanwhile.');
  expect(said).toHaveLength(1);
  expect(said[0]![0]).toContain('2 messages');
  expect(said[0]![0]).toContain('1 message had nothing to fix');
  expect(said[0]![0]).toContain('It was changed meanwhile.');
  expect(said[0]![1]).toBe('error');
  // The next one starts from zero.
  end('done', true);
  expect(said[1]![0]).toContain('1 message');
  expect(said[1]![1]).toBe('info');
});

it('says nothing about one the user stopped, or one that goes back in the queue', () => {
  const { said, end } = notice();
  end('queued', null, 1, null, 'requeued');
  end('cancelled', null);
  expect(said).toEqual([]);
});

it('counts a fix to review apart from one that failed', () => {
  const { said, end } = notice();
  end('done', true, 1);
  end('done', null, 0, null, 'finished', true);
  expect(said).toHaveLength(1);
  expect(said[0]![0]).toContain('1 fix changed too much');
  expect(said[0]![1]).toBe('info');
  // Accepting it later is not another end.
  end('done', true, 0, null, 'used', true);
  expect(said).toHaveLength(1);
});

it('offers a fix only while the reply shows the text it was made from', () => {
  const fix = (generation_id: number, before: string) => ({ generation_id, message_id: 7, before, after: 'x', why: '' });
  const chat = { fixes: { list: [fix(1, 'helo'), fix(2, 'helo'), fix(3, 'another alternate')] } } as unknown as Parameters<typeof heldFix>[0];
  expect(heldFix(chat, reply())?.generation_id).toBe(2);
  expect(heldFix(chat, reply({ id: 8 }))).toBeNull();
  expect(heldFix(chat, reply({ parts: [{ kind: 'text', content: 'edited' }] }))).toBeNull();
  queue.items = [{ id: 9, repair: { message_id: 7, changed: null, held: false } } as Generation];
  expect(heldFix(chat, reply())).toBeNull();
});

it('takes messages of the user only when asked, and counts what cannot be fixed', () => {
  const picked = [
    reply({ id: 1 }),
    reply({ id: 2, author_kind: 'user' }),
    reply({ id: 3, hidden: true }),
    reply({ id: 4, author_kind: 'narrator' }),
    reply({ id: 5, status: 'streaming' }),
    reply({ id: 6, parts: [] }),
    reply({ id: 7, author_kind: 'user', hidden: true }),
  ];
  const got = (mine: boolean) => {
    const { fix, skipped } = fixable(picked, mine);
    return [fix.map((m) => m.id), skipped];
  };
  expect(got(false)).toEqual([[1], 4]);
  expect(got(true)).toEqual([[1, 2], 5]);
});

it('says how many were skipped, once', () => {
  const { said, end, n } = notice();
  n.skip(1, 3);
  end('done', true, 1);
  end('done', true);
  expect(said[0]![0]).toContain('2 messages');
  expect(said[0]![0]).toContain('3 messages were skipped');
  // The request was refused, and all of a batch was stopped.
  n.skip(1, 2);
  n.skip(1, -2);
  end('done', true);
  expect(said[1]![0]).not.toContain('skipped');
  n.skip(1, 2);
  end('cancelled', null);
  expect(said).toHaveLength(2);
  // An earlier batch ended before the request was refused.
  n.skip(1, 3);
  end('done', true);
  n.skip(1, -3);
  end('done', true);
  expect(said[3]![0]).not.toContain('skipped');
});

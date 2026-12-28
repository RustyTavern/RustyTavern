// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, expect, it } from 'vitest';
import type { Generation, GenerationEvent, Message } from '../api/types';
import { queue } from './generation.svelte';
import { canFix } from './grammar.svelte';
import { GrammarNotice } from './grammarNotice';

const reply = (over: object = {}) =>
  ({ id: 7, author_kind: 'character', status: 'complete', parts: [{ kind: 'text', content: 'helo' }], ...over }) as unknown as Message;

afterEach(() => (queue.items = []));

it('offers a finished reply with text that is not being fixed', () => {
  expect(canFix(reply())).toBe(true);
  expect(canFix(reply({ author_kind: 'user' }))).toBe(false);
  expect(canFix(reply({ status: 'streaming' }))).toBe(false);
  expect(canFix(reply({ parts: [{ kind: 'text', content: ' ' }] }))).toBe(false);
  queue.items = [{ id: 1, repair: { message_id: 7, changed: null } } as Generation];
  expect(canFix(reply())).toBe(false);
  expect(canFix(reply({ id: 8 }))).toBe(true);
});

function notice() {
  const said: [string, string][] = [];
  let left = 0;
  const n = new GrammarNotice((text, kind) => said.push([text, kind]), () => left > 0);
  const end = (status: string, changed: boolean | null, still = 0, error: string | null = null, op = 'finished') => {
    left = still;
    n.apply({ op, generation: { chat_id: 1, status, error, repair: { message_id: 7, changed } } } as unknown as GenerationEvent);
  };
  return { said, end };
}

it('says once how all of them went', () => {
  const { said, end } = notice();
  end('done', true, 3);
  end('done', true, 2);
  end('done', false, 1);
  expect(said).toEqual([]);
  end('error', null, 0, 'The reply was left as it was. It was changed meanwhile.');
  expect(said).toHaveLength(1);
  expect(said[0]![0]).toContain('2 replies');
  expect(said[0]![0]).toContain('1 reply had nothing to fix');
  expect(said[0]![0]).toContain('It was changed meanwhile.');
  expect(said[0]![1]).toBe('error');
  // The next one starts from zero.
  end('done', true);
  expect(said[1]![0]).toContain('1 reply');
  expect(said[1]![1]).toBe('info');
});

it('says nothing about one the user stopped, or one that goes back in the queue', () => {
  const { said, end } = notice();
  end('queued', null, 1, null, 'requeued');
  end('cancelled', null);
  expect(said).toEqual([]);
});

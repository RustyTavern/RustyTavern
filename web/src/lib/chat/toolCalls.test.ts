// SPDX-License-Identifier: AGPL-3.0-or-later
import 'fake-indexeddb/auto';
import { expect, it } from 'vitest';
import type { Message } from '../api/types';
import { queue } from './generation.svelte';
import { argumentsText, callsOf, toolName } from './toolCalls';

const call = (step: number, state: string) => ({ kind: 'tool_call', content: JSON.stringify({ step, id: 'c', tool: 'roll_dice', label: 'X', arguments: {}, state }) });
const message = (status: string, parts: unknown[]) => ({ status, parts }) as unknown as Message;

it('puts each result with its call', () => {
  const m = message('complete', [
    { kind: 'text', content: 'Hi' },
    call(1, 'done'),
    call(2, 'refused'),
    { kind: 'tool_result', content: JSON.stringify({ step: 1, id: 'c', tool: 'roll_dice', text: '1d20: 4' }) },
    { kind: 'tool_call', content: 'not json' },
  ]);
  expect(callsOf(m).map((c) => [c.call.step, c.result])).toEqual([[1, '1d20: 4'], [2, null]]);
});

it('asks only while the reply is being written', () => {
  const parts = [call(1, 'asking'), call(2, 'running')];
  const states = (status: string) => callsOf(message(status, parts)).map((c) => c.call.state);
  expect(states('streaming')).toEqual(['asking', 'running']);
  expect(states('complete')).toEqual(['refused', 'may_have_run']);
});

it('words names and arguments', () => {
  expect(toolName('roll_dice', 'whatever')).toBe('Roll dice');
  expect(toolName('toString', '')).toBe('toString');
  expect(toolName('weather', 'Weather')).toBe('Weather');
  expect(argumentsText({ dice: '2d6', n: 2 })).toBe('dice: 2d6\nn: 2');
  expect(argumentsText('broken {')).toBe('broken {');
});

it('does not count a reply that waits for an answer as ahead', () => {
  const g = (id: number, status: string) => ({ id, status, kind: 'new', chat_id: id, rev: 1, priority: 0, position: id }) as never;
  queue.items = [g(1, 'waiting'), g(2, 'running'), g(3, 'queued')];
  expect(queue.ahead(queue.items[2]!)).toBe(1);
  queue.items = [];
});

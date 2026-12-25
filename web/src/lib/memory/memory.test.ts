// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { Memory, TreeNode } from '../api/types';
import { alwaysTokens, covered, endedHere, estimateTokens, lineOf, Messages, moved, nameOf, parseDepth, partsOf, topLevel } from './memory';

const node = (id: number, parent_id: number | null, deleted = false) => ({ id, parent_id, deleted }) as TreeNode;
// 1 - 2 - 3 - 5, with 4 on a branch beside 3.
const tree = [node(1, null), node(2, 1), node(3, 2), node(4, 2), node(5, 3)];
const memory = (m: Partial<Memory>) => ({ enabled: true, mode: 'always', chat_id: 9, ranges: [], made_from: [], ended: [], content: 'abcdefg', ...m }) as Memory;

it('lists a topic beside the memories it was written from', () => {
  const book = [memory({ id: 1, kind: 'memory' }), memory({ id: 2, kind: 'topic', made_from: [{ id: 1, rev: 1, turned_off: false }] })];
  expect(topLevel(book).map((m) => m.id)).toEqual([1, 2]);
});

describe('what a memory covers', () => {
  const at = (ranges: { first: number; last: number }[], messages: Messages | null = new Messages(tree, 5), chat: number | null = 9) =>
    covered(memory({ ranges }), chat, messages);

  it('counts messages along the branch', () => {
    expect(at([{ first: 2, last: 5 }])).toEqual({ kind: 'here', from: 2, to: 4, gaps: false, first: 2, onBranch: true });
    expect(at([{ first: 1, last: 1 }, { first: 3, last: 5 }])).toMatchObject({ from: 1, to: 4, gaps: true });
  });

  it('says when its last message is on another branch', () => {
    expect(at([{ first: 2, last: 4 }])).toEqual({ kind: 'here', from: 2, to: 3, gaps: false, first: 2, onBranch: false });
  });

  it('skips deleted messages, and knows when all are', () => {
    const some = new Messages([node(1, null), node(2, 1, true), node(3, 2)], 3);
    expect(at([{ first: 2, last: 3 }], some)).toEqual({ kind: 'here', from: 2, to: 2, gaps: false, first: 3, onBranch: true });
    expect(at([{ first: 2, last: 2 }], some)).toEqual({ kind: 'gone' });
  });

  it('points at the other chat, and says nothing when it does not know', () => {
    expect(at([{ first: 2, last: 4 }], null, 8)).toEqual({ kind: 'other', chat: 9, first: 2 });
    expect(at([{ first: 2, last: 4 }], null, null)).toEqual({ kind: 'other', chat: 9, first: 2 });
    expect(at([{ first: 2, last: 4 }], null)).toBeNull();
    expect(at([])).toBeNull();
  });
});

it('estimates tokens as the server does', () => {
  // rt_prompt::estimate_tokens: bytes * 2 / 7, rounded up.
  expect(['', 'a', 'abcdefg', 'éé'].map(estimateTokens)).toEqual([0, 1, 2, 2]);
});

it('counts only the memories that are always in this prompt', () => {
  const messages = new Messages(tree, 5);
  const here = memory({ ranges: [{ first: 1, last: 3 }] });
  const list = [
    here,
    memory({ chat_id: null }),
    memory({ enabled: false }),
    memory({ mode: 'keyword' }),
    memory({ ranges: [{ first: 1, last: 4 }] }),
    memory({ chat_id: 7, ranges: [{ first: 90, last: 91 }] }),
  ];
  expect(alwaysTokens(list, 9, messages)).toBe(6);
  // An arc off this branch gives way to the scenes that are on it.
  const scene = (id: number, last: number) => memory({ id, enabled: false, ranges: [{ first: last, last }] });
  const arc = memory({ id: 3, content: 'a'.repeat(70), ranges: [{ first: 1, last: 4 }], made_from: [1, 2].map((id) => ({ id, rev: 1, turned_off: true })) });
  expect(alwaysTokens([scene(1, 1), scene(2, 4), arc], 9, messages)).toBe(2);
  expect(alwaysTokens([scene(1, 1), scene(2, 4), arc], 9, new Messages(tree, 4))).toBe(20);
});

it('counts a fact with whom it is with, and not on a branch without its message', () => {
  const messages = new Messages(tree, 5);
  const debt = memory({ kind: 'relationship', chat_id: null, title: 'Rin', content: 'owes her' });
  expect(lineOf(debt)).toBe('Rin: owes her');
  expect(alwaysTokens([debt], 9, messages)).toBe(estimateTokens('Rin: owes her'));
  const from = (message_id: number, chat_id = 9) => ({ ...debt, learned_from: { chat_id, message_id } });
  expect(alwaysTokens([from(3)], 9, messages)).toBe(estimateTokens('Rin: owes her'));
  expect(alwaysTokens([from(4)], 9, messages)).toBe(0);
  expect(alwaysTokens([from(90, 7)], 9, messages)).toBe(estimateTokens('Rin: owes her'));
});

it('counts a fact until where it ended, and on the other branches', () => {
  const at = (message_id: number, chat_id = 9) => ({ chat_id, message_id });
  const fact = (...ended: { chat_id: number; message_id: number }[]) => memory({ kind: 'fact', chat_id: null, learned_from: at(2), ended });
  const cost = (m: Memory, head = 5, nodes = tree) => alwaysTokens([m], 9, new Messages(nodes, head));
  expect([cost(fact(at(3))), cost(fact(at(4))), cost(fact(at(3)), 4)]).toEqual([0, 2, 2]);
  expect(cost(fact(at(1, 7)))).toBe(0);
  expect(endedHere(fact(at(3), at(4), at(1, 7)), 9, new Messages(tree, 5))).toEqual([at(3), at(1, 7)]);
  // Deleted from the middle, the story still went through both.
  const gone = [node(1, null), node(2, 1, true), node(3, 2, true), node(5, 3)];
  expect([cost(fact(), 5, gone), cost(fact(at(3)), 5, gone)]).toEqual([2, 0]);
});

it('lists what a memory was made from inside it, however deep, and loses none', () => {
  const made = (id: number, ...from: number[]) => memory({ id, made_from: from.map((f) => ({ id: f, rev: 1, turned_off: true })) });
  // 5 was made from 4 and 3, and 4 from 1, 2 and one that is gone.
  const book = [made(1), made(2), made(4, 2, 1, 99), made(3), made(5, 4, 3), made(6)];
  const ids = (l: Memory[]) => l.map((m) => m.id);
  expect(ids(topLevel(book))).toEqual([5, 6]);
  expect(ids(partsOf(book[4]!, book))).toEqual([4, 3]);
  expect(ids(partsOf(book[2]!, book))).toEqual([1, 2]);
  // With the arc in the trash its scenes are listed again.
  expect(ids(topLevel(book.filter((m) => m.id < 4)))).toEqual([1, 2, 3]);
});

it('names a memory by its title, else by how it starts', () => {
  expect(nameOf({ title: 'Gate', content: 'x' })).toBe('Gate');
  expect(nameOf({ title: '', content: '\nFirst line\nsecond' })).toBe('First line');
  expect(nameOf({ title: '', content: 'a'.repeat(50) })).toBe(`${'a'.repeat(40)}…`);
});

describe('moving a memory', () => {
  const list = (...orders: number[]) => orders.map((order, i) => ({ id: i + 1, order }));
  const after = (l: { id: number; order: number }[], from: number, to: number) => {
    const changes = new Map(moved(l, from, to).map((o) => [o.id, o.order]));
    return l
      .map((m) => ({ id: m.id, order: changes.get(m.id) ?? m.order }))
      .sort((a, b) => a.order - b.order || a.id - b.id)
      .map((m) => m.id);
  };

  it('changes only the one that moves when there is room', () => {
    expect(moved(list(100, 110, 120), 2, 1)).toEqual([{ id: 3, order: 105 }]);
    expect(moved(list(100, 110, 120), 1, 0)).toEqual([{ id: 2, order: 90 }]);
    expect(moved(list(100, 110, 120), 0, 2)).toEqual([{ id: 1, order: 130 }]);
  });

  it('numbers the book again when there is none', () => {
    expect(after(list(5, 6, 7), 2, 1)).toEqual([1, 3, 2]);
    expect(after(list(5, 5, 5), 0, 1)).toEqual([2, 1, 3]);
    expect(after(list(-1_000_000, 0), 1, 0)).toEqual([2, 1]);
  });

  it('does nothing past the ends', () => {
    expect(moved(list(1, 2), 0, -1)).toEqual([]);
    expect(moved(list(1, 2), 1, 2)).toEqual([]);
  });
});

describe('a typed depth', () => {
  it('is a whole number up to what the server takes', () => {
    expect(['0', ' 7 ', '1000'].map(parseDepth)).toEqual([0, 7, 1000]);
    expect(['', ' ', '-1', '1.5', '1001', 'x'].map(parseDepth)).toEqual([null, null, null, null, null, null]);
  });
});

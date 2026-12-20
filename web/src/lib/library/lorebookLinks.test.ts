// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, test } from 'vitest';
import { attachable, baseRev, characterRows, chatRows, parsePriority, sourceKind, type LinkView } from './lorebookLinks';

const link = (lorebook_id: number, scope: string, mode: LinkView['mode'], priority: number | null = null, rev = 1): LinkView => ({
  lorebook_id,
  name: `Book ${lorebook_id}`,
  scope,
  mode,
  priority,
  book_priority: 10,
  rev,
});

describe('sourceKind', () => {
  test('reads the scope kind', () => {
    expect(sourceKind('global')).toBe('global');
    expect(sourceKind('character:4')).toBe('character');
    expect(sourceKind('group:2')).toBe('group');
    expect(sourceKind('chat')).toBe('chat');
  });
});

describe('chatRows', () => {
  const books = [
    { id: 1, name: 'World', priority: 10, source: 'global', active: true },
    { id: 2, name: 'Hero', priority: 10, source: 'character:4', active: false },
    { id: 3, name: 'Party', priority: 50, source: 'group:2', active: true },
    { id: 4, name: 'Here', priority: 99, source: 'chat', active: true },
  ];
  const links = [link(2, 'chat:7', 'off', null, 3), link(3, 'group:2', 'on', 50, 2), link(4, 'chat:7', 'on', 99, 5)];

  test('the chat edits its own and its group attachments and toggles wider ones', () => {
    const rows = chatRows(books, links, 7, 2);
    expect(rows.map((r) => [r.id, r.source, !!r.link, r.canToggle, r.active])).toEqual([
      [1, 'global', false, true, true],
      [2, 'character', false, true, false],
      [3, 'group', true, true, true],
      [4, 'chat', true, false, true],
    ]);
    expect(rows[3]!.link?.rev).toBe(5);
  });

  test('a solo chat does not edit group attachments', () => {
    expect(chatRows(books, links, 7, null)[2]!.link).toBeNull();
  });

  test('an attachment that is off is not an editable link', () => {
    const off = [link(4, 'chat:7', 'off')];
    expect(chatRows([books[3]!], off, 7, null)[0]!.link).toBeNull();
  });
});

describe('characterRows', () => {
  const all = [
    { id: 1, name: 'World', priority: 5 },
    { id: 2, name: 'Hero', priority: 10 },
    { id: 3, name: 'Old', priority: 1 },
  ];

  test('globals and attachments, highest priority first, a book once', () => {
    const rows = characterRows([1, 2, 99], all, [link(2, 'character:4', 'on', 20), link(3, 'character:4', 'none')]);
    expect(rows.map((r) => [r.id, r.source, r.priority])).toEqual([
      [2, 'character', 20],
      [1, 'global', 5],
    ]);
  });

  test('an attachment without a priority uses the book priority', () => {
    const r = characterRows([], all, [link(2, 'character:4', 'on')])[0]!;
    expect(r.priority).toBe(10);
    expect(r.bookPriority).toBe(10);
  });
});

describe('attachable', () => {
  test('leaves out books already attached here, keeps global ones', () => {
    const all = [
      { id: 1, name: 'b', priority: 0 },
      { id: 2, name: 'a', priority: 0 },
      { id: 3, name: 'c', priority: 0 },
    ];
    const rows = characterRows([1], all, [link(3, 'character:4', 'on')]);
    expect(attachable(all, rows).map((b) => b.id)).toEqual([2, 1]);
  });
});

describe('baseRev', () => {
  test('is the row rev in that scope, whatever its mode, else 0', () => {
    const links = [link(1, 'chat:7', 'none', null, 4), link(1, 'group:2', 'on', null, 9)];
    expect(baseRev(links, 1, 'chat:7')).toBe(4);
    expect(baseRev(links, 1, 'group:2')).toBe(9);
    expect(baseRev(links, 1, 'chat:8')).toBe(0);
  });
});

describe('parsePriority', () => {
  test('empty clears, whole numbers pass, the rest is refused', () => {
    expect(parsePriority('  ')).toBeNull();
    expect(parsePriority('-3')).toBe(-3);
    expect(parsePriority('12')).toBe(12);
    expect(parsePriority('1.5')).toBeUndefined();
    expect(parsePriority('x')).toBeUndefined();
  });
});

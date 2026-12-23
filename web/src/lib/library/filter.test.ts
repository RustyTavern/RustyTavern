// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { CharacterEntry } from '../api/types';
import { apply, chunk, emptyFilter, tagCounts } from './filter';

function c(id: number, name: string, extra: Partial<CharacterEntry> = {}): CharacterEntry {
  return {
    id,
    name,
    creator: null,
    image: null,
    animated: false,
    favorite: false,
    tags: [],
    chats: 0,
    last_chat_at: null,
    created_at: id,
    updated_at: id,
    rev: 1,
    ...extra,
  };
}

const all = [
  c(1, 'Ava the Innkeeper', { tags: [1, 2], chats: 5, last_chat_at: 100 }),
  c(2, 'bo', { creator: 'Mira', tags: [2], favorite: true }),
  c(3, 'Character 10', { chats: 9, last_chat_at: 50 }),
  c(4, 'Character 9', { tags: [1] }),
];

describe('library filter', () => {
  it('matches every word in name or creator, any case', () => {
    expect(apply(all, { ...emptyFilter(), q: 'inn AVA' }).map((x) => x.id)).toEqual([1]);
    expect(apply(all, { ...emptyFilter(), q: 'mira' }).map((x) => x.id)).toEqual([2]);
    expect(apply(all, { ...emptyFilter(), q: 'ava mira' })).toEqual([]);
  });

  it('shows one collection when given its members', () => {
    const f = { ...emptyFilter(), collection: 7 };
    expect(apply(all, f, new Set([4, 1])).map((x) => x.id)).toEqual([1, 4]);
    expect(apply(all, f, new Set())).toEqual([]);
    expect(apply(all, f)).toHaveLength(4);
  });

  it('needs every chosen tag', () => {
    expect(apply(all, { ...emptyFilter(), tags: [1, 2] }).map((x) => x.id)).toEqual([1]);
    expect(apply(all, { ...emptyFilter(), tags: [2] }).map((x) => x.id)).toEqual([2, 1]);
    expect(apply(all, { ...emptyFilter(), notTags: [1] }).map((x) => x.id)).toEqual([2, 3]);
    expect(apply(all, { ...emptyFilter(), tags: [2], notTags: [1] }).map((x) => x.id)).toEqual([2]);
  });

  it('puts favorites first and sorts names naturally', () => {
    expect(apply(all, emptyFilter()).map((x) => x.id)).toEqual([2, 1, 4, 3]);
    expect(apply(all, { ...emptyFilter(), favorites: true }).map((x) => x.id)).toEqual([2]);
  });

  it('sorts by chats, last chat and newest', () => {
    expect(apply(all, { ...emptyFilter(), sort: 'chats' }).map((x) => x.id)).toEqual([2, 3, 1, 4]);
    expect(apply(all, { ...emptyFilter(), sort: 'last_chat' }).map((x) => x.id)).toEqual([2, 1, 3, 4]);
    expect(apply(all, { ...emptyFilter(), sort: 'created' }).map((x) => x.id)).toEqual([2, 4, 3, 1]);
  });

  it('counts tags and chunks rows', () => {
    expect([...tagCounts(all)]).toEqual([
      [1, 2],
      [2, 2],
    ]);
    expect(chunk([1, 2, 3, 4, 5], 2)).toEqual([[1, 2], [3, 4], [5]]);
    expect(chunk([], 3)).toEqual([]);
  });
});

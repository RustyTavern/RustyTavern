// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { CharacterEntry, CharacterPlace } from '../api/types';
import { byCreator, membersOf, mergePlaces } from './shelves';

const place = (character_id: number, place_rev: number, ...collection_ids: number[]): CharacterPlace => ({ character_id, place_rev, collection_ids });

describe('character collections', () => {
  it('keeps the newer of two answers', () => {
    const now = mergePlaces(new Map(), [place(1, 2, 7), place(2, 1, 7, 8)]);
    expect([...membersOf(now, 7)]).toEqual([1, 2]);
    const late = mergePlaces(now, [place(1, 1), place(2, 2, 8)]);
    expect([...membersOf(late, 7)]).toEqual([1]);
    expect([...membersOf(late, 8)]).toEqual([2]);
    expect([...membersOf(now, 8)]).toEqual([2]);
  });
});

describe('creator page', () => {
  it('finds a creator whatever the case, and never matches part of a name', () => {
    const c = (id: number, creator: string | null) => ({ id, creator }) as CharacterEntry;
    const all = [c(1, 'Mira'), c(2, ' mira '), c(3, 'Miranda'), c(4, null)];
    expect(byCreator(all, 'MIRA').map((x) => x.id)).toEqual([1, 2]);
  });
});

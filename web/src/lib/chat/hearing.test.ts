// SPDX-License-Identifier: AGPL-3.0-or-later
import { expect, it } from 'vitest';
import type { Member } from '../api/types';
import { choices, heardByText, toggled } from './hearing';

const member = (character_id: number, name: string, left: number | null = null) => ({ character_id, name, position: character_id, left_at_message_id: left }) as Member;
const all = [member(1, 'Ann'), member(2, 'Bo'), member(3, 'Cy', 9)];
const ids = (list: Member[]) => list.map((m) => m.character_id);

it('offers who is here, and who is listed but left', () => {
  expect(ids(choices(all, []))).toEqual([1, 2]);
  expect(ids(choices(all, [3]))).toEqual([1, 2, 3]);
  expect(ids(choices(all, [], 1))).toEqual([2]);
  expect(ids(choices(all, [1], 1))).toEqual([1, 2]);
});

it('goes back to everyone when all are picked or none', () => {
  const here = choices(all, []);
  expect(toggled([], 1, here)).toEqual([1]);
  expect(toggled([1], 2, here)).toEqual([]);
  expect(toggled([1], 1, here)).toEqual([]);
});

it('names who hears it', () => {
  expect(heardByText(all, [1])).toBe('Only Ann hears this');
  expect(heardByText(all, [1, 3])).toBe('Only Ann, Cy hear this');
});

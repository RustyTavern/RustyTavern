// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { asBook, patch, rebase, splitList } from './editor';

describe('card patches', () => {
  it('sends only changed keys and null for removed ones', () => {
    const base = { name: 'Ava', description: 'x', alternate_greetings: ['a'], tags: ['t'] };
    const draft = { name: 'Ava', description: 'y', alternate_greetings: ['a', 'b'] };
    expect(patch(base, draft)).toEqual({ description: 'y', alternate_greetings: ['a', 'b'], tags: null });
    expect(patch(base, structuredClone(base))).toEqual({});
  });

  it('keeps edits to different fields from both sides', () => {
    const base = { name: 'Ava', description: 'x', scenario: 's' };
    const draft = { ...base, description: 'mine' };
    const server = { ...base, scenario: 'theirs' };
    const r = rebase(base, draft, server);
    expect(r.conflicts).toEqual([]);
    expect(r.draft).toEqual({ name: 'Ava', description: 'mine', scenario: 'theirs' });
  });

  it('reports a field both sides changed differently', () => {
    const base = { name: 'Ava', description: 'x' };
    const r = rebase(base, { ...base, description: 'mine' }, { ...base, description: 'theirs' });
    expect(r.conflicts).toEqual(['description']);
    expect(r.draft.description).toBe('mine');
  });

  it('does not report the same change made on both sides', () => {
    const base = { name: 'Ava', description: 'x' };
    const r = rebase(base, { ...base, description: 'same' }, { ...base, description: 'same' });
    expect(r.conflicts).toEqual([]);
  });

  it('replays a removal', () => {
    const base = { name: 'Ava', tags: ['a'] };
    const r = rebase(base, { name: 'Ava' }, { name: 'Ava', tags: ['a'], scenario: 'new' });
    expect(r.draft).toEqual({ name: 'Ava', scenario: 'new' });
  });

  it('splits lists and reads lorebooks', () => {
    expect(splitList(' a, b ,,c ')).toEqual(['a', 'b', 'c']);
    expect(asBook(null)).toBeNull();
    expect(asBook({ name: 'x' })?.entries).toEqual([]);
  });
});

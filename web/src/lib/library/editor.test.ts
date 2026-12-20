// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { asBook, patch, rebase, revert, splitList } from './editor';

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

describe('undoing a save', () => {
  it('puts every saved field back and removes fields the save added', () => {
    const before = { name: 'Aria', description: 'A bard.', tags: ['music'] };
    const sent = patch(before, { name: 'Aria', description: 'A traveling bard.', scenario: 'A tavern.' });
    expect(sent).toEqual({ description: 'A traveling bard.', scenario: 'A tavern.', tags: null });
    const undo = revert(before, sent);
    expect(undo).toEqual({ description: 'A bard.', scenario: null, tags: ['music'] });
    // Applying both in turn gives back the fields from before.
    const after: Record<string, unknown> = { name: 'Aria', description: 'A traveling bard.', scenario: 'A tavern.' };
    for (const [k, v] of Object.entries(undo)) {
      if (v === null) delete after[k];
      else after[k] = v;
    }
    expect(after).toEqual(before);
  });
});

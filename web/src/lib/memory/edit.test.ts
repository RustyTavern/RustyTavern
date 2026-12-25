// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import 'fake-indexeddb/auto';
import { afterEach, expect, it, vi } from 'vitest';
import { ApiError, http, NetworkError } from '../api/http';
import type { Memory } from '../api/types';
import { MemoryEdit } from './edit.svelte';

let id = 0;
const stored = (m: Partial<Memory> = {}) => ({ id, rev: 1, title: 'Gate', content: 'Old', keywords: ['a'], mode: 'always', stale: false, ...m }) as Memory;
const conflict = (current: Memory) => new ApiError(409, { error: 'conflict', message: '', outcome: 'not_applied', current } as never);

async function open(m: Memory | null = (id++, stored())) {
  const e = new MemoryEdit(m, 1);
  await e.restore();
  return e;
}

afterEach(() => vi.restoreAllMocks());

it('takes a newer text while nothing is typed', async () => {
  const e = await open();
  e.follow(stored({ rev: 2, content: 'New' }));
  expect([e.content, e.dirty]).toEqual(['New', false]);
});

it('keeps typed text, and saves on the revision it started from', async () => {
  const e = await open();
  e.content = 'Mine';
  e.follow(stored({ rev: 2, content: 'Theirs' }));
  expect(e.content).toBe('Mine');
  const post = vi.spyOn(http, 'post').mockRejectedValueOnce(conflict(stored({ rev: 2, content: 'Theirs' })));
  expect(await e.save()).toBeNull();
  expect(post.mock.lastCall![1]).toMatchObject({ base_rev: 1, content: 'Mine' });
  expect([e.theirs?.content, e.content]).toEqual(['Theirs', 'Mine']);

  // Keep mine goes over exactly the version that was shown.
  post.mockResolvedValueOnce(stored({ rev: 3, content: 'Mine' }) as never);
  await e.save(true);
  expect(post.mock.lastCall![1]).toMatchObject({ base_rev: 2, content: 'Mine' });
  expect([e.theirs, e.dirty]).toEqual([null, false]);
});

it('take theirs shows the newest one', async () => {
  const e = await open();
  e.content = 'Mine';
  vi.spyOn(http, 'post').mockRejectedValueOnce(conflict(stored({ rev: 2, content: 'Theirs' })));
  await e.save();
  e.follow(stored({ rev: 3, content: 'Newer' }));
  e.takeTheirs();
  expect([e.content, e.theirs, e.dirty]).toEqual(['Newer', null, false]);
});

it('a switch changed elsewhere is no conflict', async () => {
  const e = await open();
  e.content = 'Mine';
  const post = vi
    .spyOn(http, 'post')
    .mockRejectedValueOnce(conflict(stored({ rev: 2, enabled: false })))
    .mockResolvedValueOnce(stored({ rev: 3, content: 'Mine' }) as never);
  expect((await e.save())?.rev).toBe(3);
  expect(post.mock.lastCall![1]).toMatchObject({ base_rev: 2 });
});

it('text typed while a save is under way stays', async () => {
  const e = await open();
  e.content = 'Mine';
  let answer!: (m: Memory) => void;
  vi.spyOn(http, 'post').mockReturnValueOnce(new Promise((ok) => (answer = ok as never)));
  const saving = e.save();
  e.content = 'Mine and more';
  answer(stored({ rev: 2, content: 'Mine' }));
  await saving;
  expect([e.content, e.dirty]).toEqual(['Mine and more', true]);
});

it('trying a save again after a lost answer is the same operation', async () => {
  const e = await open(null);
  e.content = 'New memory';
  const post = vi.spyOn(http, 'post').mockRejectedValue(new NetworkError(null));
  const op = async () => {
    await e.save().catch(() => undefined);
    return (post.mock.lastCall![1] as { op_id: string }).op_id;
  };
  const first = await op();
  expect(await op()).toBe(first);
  e.content = 'Another memory';
  expect(await op()).not.toBe(first);
});

it('unsaved text comes back with the revision it started from', async () => {
  const e = await open();
  e.content = 'Mine';
  e.keep();
  e.close();
  const again = await open(stored({ rev: 2, content: 'Theirs' }));
  expect([again.content, again.restored]).toEqual(['Mine', true]);
  const post = vi.spyOn(http, 'post').mockRejectedValueOnce(conflict(stored({ rev: 2, content: 'Theirs' })));
  await again.save();
  expect(post.mock.lastCall![1]).toMatchObject({ base_rev: 1 });
  again.discard();
  again.close();
  expect((await open(stored({ rev: 2, content: 'Theirs' }))).restored).toBe(false);
});

it('writes a new fact without a title, and keeps it apart from a new memory', async () => {
  const e = new MemoryEdit(null, 40, { kind: 'relationship', character_id: 3 });
  await e.restore();
  e.title = 'Rin';
  e.content = 'owes her';
  e.keep();
  e.close();
  const memory = new MemoryEdit(null, 40);
  await memory.restore();
  expect(memory.content).toBe('');
  const again = new MemoryEdit(null, 40, { kind: 'relationship', character_id: 3 });
  await again.restore();
  expect([again.title, again.content]).toEqual(['Rin', 'owes her']);
  const post = vi.spyOn(http, 'post').mockResolvedValue(stored({ kind: 'relationship', title: 'Rin', content: 'owes her', keywords: [] }) as never);
  await again.save();
  expect(post.mock.lastCall![1]).toMatchObject({ kind: 'relationship', character_id: 3, title: 'Rin', content: 'owes her' });
  expect(post.mock.lastCall![1]).not.toHaveProperty('keywords');
  // The name typed before the kind was changed is not sent.
  const fact = new MemoryEdit(null, 41, { kind: 'relationship', character_id: 3 });
  fact.title = 'Rin';
  fact.content = 'limps';
  fact.item = { kind: 'fact', character_id: 3 };
  await fact.save();
  expect(post.mock.lastCall![1]).toMatchObject({ kind: 'fact', title: '', content: 'limps' });
});

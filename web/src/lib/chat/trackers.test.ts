// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import 'fake-indexeddb/auto';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ApiError, http } from '../api/http';
import type { ChatTrackers, TrackerState } from '../api/types';
import { ChatState } from './chat.svelte';
import { freeName, sameValue, type StateEdit, Trackers, typedValue, withoutIds } from './trackers.svelte';

const fields = [
  { id: 1, name: 'Place', kind: 'text' },
  { id: 2, name: 'Open', kind: 'list' },
  { id: 3, name: 'Characters', kind: 'characters', fields: [{ id: 4, name: 'Health', kind: 'number', min: 0, max: 100 }] },
];
const state = (rev: number, values: Record<string, unknown>) => ({ id: 9, message_id: 5, swipe_index: 0, values, edited: false, rev, updated_at: 0 }) as TrackerState;
const viewOf = (s: TrackerState | null) =>
  ({ trackers: [{ tracker: { id: 7, name: 'Notes', fields, rev: 1 }, on: true, rev: 1, state: s }], update: null, every: 1, needs_a_person: false }) as unknown as ChatTrackers;
const conflict = (current: TrackerState) => new ApiError(409, { error: 'conflict', message: '', outcome: 'not_applied', current } as never);

/** What the server has. */
let stored: TrackerState | null;
let chat = 100;

beforeEach(() => {
  vi.spyOn(http, 'get').mockImplementation((async () => viewOf(stored)) as never);
});
afterEach(() => vi.restoreAllMocks());

async function open(values: Record<string, unknown>, id = ++chat): Promise<{ all: Trackers; e: StateEdit }> {
  stored = state(1, values);
  const all = new ChatState(id).trackers;
  await all.load();
  const e = all.edit(7);
  await e.restore();
  return { all, e };
}

/** Another device or the model changed it. */
async function changed(all: Trackers, rev: number, values: Record<string, unknown>) {
  stored = state(rev, values);
  await all.load();
}

it('saves only what was typed, on the state on screen', async () => {
  const { e } = await open({ 1: 'Docks', 3: { Mira: { 4: 60 } } });
  e.type([3, 'Mira', 4], '75');
  e.type([2], 'find the key\n\n leave ');
  expect([e.changed, e.conflicted]).toEqual([true, false]);
  const post = vi.spyOn(http, 'post').mockImplementation((async () => (stored = state(2, { 1: 'Docks', 2: ['find the key', 'leave'], 3: { Mira: { 4: 75 } } }))) as never);
  expect(await e.save()).toBe(true);
  expect(post.mock.lastCall![1]).toMatchObject({ seen: { id: 9, rev: 1 }, values: { 2: ['find the key', 'leave'], 3: { Mira: { 4: '75' } } } });
  expect([e.changed, e.text([3, 'Mira', 4]), e.text([2])]).toEqual([false, '75', 'find the key\nleave']);
});

it('follows a new state where nothing is typed, and asks where the same value changed', async () => {
  const { all, e } = await open({ 1: 'Docks', 2: ['a'] });
  e.type([1], 'Harbor');
  await changed(all, 2, { 1: 'Docks', 2: ['b'] });
  expect([e.text([1]), e.text([2]), e.conflicted]).toEqual(['Harbor', 'b', false]);
  await changed(all, 3, { 1: 'Market', 2: ['b'] });
  expect([e.text([1]), e.stored([1]), e.conflict([1])]).toEqual(['Harbor', 'Market', true]);
  e.keepMine([1]);
  expect([e.text([1]), e.conflicted, e.changed]).toEqual(['Harbor', false, true]);
  await changed(all, 4, { 1: 'Castle' });
  e.drop([1]);
  expect([e.text([1]), e.changed]).toEqual(['Castle', false]);
});

it('a refused save goes again when other values changed, and stops when the same one did', async () => {
  const { e } = await open({ 1: 'Docks', 2: ['a'] });
  e.type([1], 'Harbor');
  const post = vi.spyOn(http, 'post');
  post.mockImplementationOnce(async () => {
    stored = state(2, { 1: 'Docks', 2: ['b'] });
    throw conflict(stored);
  });
  post.mockImplementationOnce((async () => (stored = state(3, { 1: 'Harbor', 2: ['b'] }))) as never);
  expect(await e.save()).toBe(true);
  expect(post.mock.lastCall![1]).toMatchObject({ seen: { rev: 2 }, values: { 1: 'Harbor' } });

  e.type([1], 'Tower');
  post.mockImplementationOnce(async () => {
    stored = state(4, { 1: 'Cellar' });
    throw conflict(stored);
  });
  const before = post.mock.calls.length;
  expect(await e.save()).toBe(false);
  expect(post.mock.calls.length).toBe(before + 1);
  expect([e.text([1]), e.conflict([1]), e.stored([1])]).toEqual(['Tower', true, 'Cellar']);
});

it('keeps what is typed while a save is on its way', async () => {
  const { e } = await open({ 1: 'Docks' });
  e.type([1], 'Harbor');
  vi.spyOn(http, 'post').mockImplementationOnce((async () => {
    e.type([1], 'Harbor at night');
    return (stored = state(2, { 1: 'Harbor' }));
  }) as never);
  await e.save();
  expect([e.text([1]), e.changed, e.conflicted]).toEqual(['Harbor at night', true, false]);
});

it('brings typed text back after a reload, also for a character that is gone', async () => {
  const { e } = await open({ 3: { Mira: { 4: 60 } } });
  e.type([3, 'Mira', 4], '10');
  await new Promise((r) => setTimeout(r, 400));
  const again = await open({ 3: {} }, chat);
  expect(again.e.characters(3)).toEqual(['Mira']);
  expect([again.e.text([3, 'Mira', 4]), again.e.conflicted]).toEqual(['10', true]);
  again.e.discard();
  expect(again.e.characters(3)).toEqual([]);
});

it('a blank line in a list stays while typing and is no change', async () => {
  const { all, e } = await open({ 2: ['a'] });
  e.type([2], 'a\n');
  expect([e.text([2]), e.changed]).toEqual(['a\n', false]);
  await changed(all, 2, { 2: ['b'] });
  expect([e.text([2]), e.changed, e.conflicted]).toEqual(['b', false, false]);
});

it('an answer from before a change does not go over it', async () => {
  const { all } = await open({ 1: 'Docks' });
  const old = viewOf(stored);
  let release = () => {};
  vi.mocked(http.get).mockImplementationOnce((() => new Promise((r) => (release = () => r(old)))) as never);
  const loading = all.load();
  vi.spyOn(http, 'post').mockImplementationOnce((async () => (stored = state(2, { 1: 'Harbor' }))) as never);
  await all.change(7, () => ({ 1: 'Harbor' }));
  release();
  await Promise.resolve();
  expect(all.list[0]!.state!.values[1]).toBe('Harbor');
  await loading;
  expect(all.list[0]!.state!.values[1]).toBe('Harbor');
});

it('reads values as the server does', () => {
  expect([typedValue('text', ' '), typedValue('number', ' 5 '), typedValue('list', '\n')]).toEqual([null, '5', null]);
  expect([sameValue('number', '75', '75.0'), sameValue('number', '', '0'), sameValue('text', 'a', 'a ')]).toEqual([true, false, true]);
});

it('names and fields for a copy', () => {
  expect(freeName('Stats', ['stats', 'Stats 2'])).toBe('Stats 3');
  expect(freeName('x'.repeat(70), ['x'.repeat(60)])).toBe('x'.repeat(58) + ' 2');
  expect(withoutIds(fields as never)[2]).toMatchObject({ id: 0, fields: [{ id: 0, name: 'Health', min: 0 }] });
});

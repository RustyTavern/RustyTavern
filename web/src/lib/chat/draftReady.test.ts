// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { GenerationEvent } from '../api/types';
import { DraftReady, memoryDrafts, SETTLE_MS, summaryDrafts } from './draftReady.svelte';

let shown: { id: number; text: string; run: () => void }[] = [];
let seq = 0;
let visible = true;
let reviewing: number[] = [];
let opened: number[] = [];
let ready: DraftReady;

beforeEach(() => {
  vi.useFakeTimers();
  shown = [];
  visible = true;
  reviewing = [];
  opened = [];
  ready = new DraftReady(summaryDrafts, {
    toast: (text, _kind, action) => (shown.push({ id: ++seq, text, run: action.run }), seq),
    dismissToast: (id) => (shown = shown.filter((x) => x.id !== id)),
    toastShown: (id) => shown.some((x) => x.id === id),
    pageVisible: () => visible,
    reviewing: (id) => reviewing.includes(id),
    chatTitle: (id) => `Chat ${id}`,
    review: (id) => opened.push(id),
  });
});
afterEach(() => vi.useRealTimers());

const send = (op: string, chat_id: number, draft: string | null, kind = 'summary') =>
  ready.apply({ op, generation: { id: chat_id, chat_id, kind, draft } } as unknown as GenerationEvent);
const settle = () => vi.advanceTimersByTime(SETTLE_MS);
const texts = () => shown.map((x) => x.text);

it('says once that a draft is ready and opens the summary', () => {
  send('finished', 1, 'open');
  settle();
  expect(texts()).toEqual(['Summary draft ready in Chat 1']);
  expect([ready.covers(1), ready.covers(2)]).toEqual([true, false]);
  shown[0]!.run();
  expect(opened).toEqual([1]);
  shown = [];
  expect(ready.covers(1)).toBe(false);
  // Edited in some tab: still the same draft.
  send('draft', 1, 'open');
  settle();
  expect(texts()).toEqual([]);
});

it('says nothing for one saved without review, one with no text, or a reply', () => {
  send('finished', 1, 'open');
  send('draft', 1, 'accepted');
  send('finished', 2, null);
  send('finished', 3, null, 'new');
  settle();
  expect(texts()).toEqual([]);
});

it('speaks up for the part a stopped catch-up left, and for a job a restart cut off', () => {
  send('finished', 1, null);
  send('draft', 1, 'open');
  settle();
  expect(texts()).toEqual(['Summary draft ready in Chat 1']);
  send('interrupted', 2, 'open');
  settle();
  expect(texts()).toEqual(['Summary drafts ready in 2 chats, the newest in Chat 2']);
});

it('says nothing while the panel is on screen', () => {
  reviewing = [1];
  send('finished', 1, 'open');
  settle();
  expect(texts()).toEqual([]);
});

it('goes when the draft is dealt with elsewhere', () => {
  for (const id of [1, 2]) send('finished', id, 'open');
  settle();
  send('draft', 2, 'discarded');
  expect(texts()).toEqual(['Summary draft ready in Chat 1']);
  send('draft', 1, 'accepted');
  expect(texts()).toEqual([]);
});

it('waits until a hidden page is looked at', () => {
  const listeners: (() => void)[] = [];
  vi.stubGlobal('document', { addEventListener: (_: string, fn: () => void) => listeners.push(fn) });
  const host = (ready as unknown as { host: ConstructorParameters<typeof DraftReady>[1] }).host;
  ready = new DraftReady(summaryDrafts, host);
  vi.unstubAllGlobals();
  visible = false;
  for (const id of [1, 2, 3]) send('finished', id, 'open');
  settle();
  send('draft', 3, 'accepted');
  expect(texts()).toEqual([]);
  visible = true;
  listeners.forEach((fn) => fn());
  expect(texts()).toEqual(['Summary drafts ready in 2 chats, the newest in Chat 2']);
});

it('speaks for a memory the model wrote, until it is saved or discarded', () => {
  const host = (ready as unknown as { host: ConstructorParameters<typeof DraftReady>[1] }).host;
  ready = new DraftReady(memoryDrafts, host);
  const memory = (op: string, id: number, output: string, owner = 'core:memory') =>
    ready.apply({ op, generation: { id, chat_id: 1, kind: 'text', owner, output } } as unknown as GenerationEvent);
  memory('finished', 1, 'They met.', 'core:tags');
  memory('finished', 2, '');
  settle();
  expect(texts()).toEqual([]);
  memory('finished', 3, 'They met.');
  memory('finished', 4, '');
  settle();
  expect(texts()).toEqual(['Memory draft ready in Chat 1']);
  memory('used', 3, 'They met.');
  expect(texts()).toEqual([]);
});

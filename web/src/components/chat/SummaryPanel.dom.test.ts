// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// Another tab's summary must be shown, or be a conflict, however its event
// falls against this tab's own save (#622, #624).
import 'fake-indexeddb/auto';
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { ApiError, http } from '../../lib/api/http';
import type { StoredSummary } from '../../lib/api/types';
import { ChatState } from '../../lib/chat/chat.svelte';
import SummaryPanel from './SummaryPanel.svelte';

// ExpandBox measures its box with a ResizeObserver, which jsdom lacks.
globalThis.ResizeObserver ??= class { observe() {} disconnect() {} } as unknown as typeof ResizeObserver;

const summary = (rev: number, content: string) =>
  ({ chat_id: 1, rev, content, last_message_id: 1, cleared: false, source: 'manual' }) as unknown as StoredSummary;

function open(stored: StoredSummary | null = null) {
  const chat = new ChatState(1);
  chat.head = 1;
  chat.summary.loaded = true;
  chat.summary.open = true;
  chat.summary.summary = stored;
  const held: { ok: (v: unknown) => void; fail: (e: unknown) => void }[] = [];
  vi.spyOn(http, 'get').mockResolvedValue([] as never);
  const post = vi.spyOn(http, 'post').mockImplementation((() => new Promise((ok, fail) => held.push({ ok, fail }))) as never);
  render(SummaryPanel, { chat });
  const box = screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Summary text' });
  return {
    chat,
    box,
    type: (value: string) => fireEvent.input(box, { target: { value } }),
    press: (name: string) => fireEvent.click(screen.getByRole('button', { name })),
    answer: (v: unknown) => held.shift()!.ok(v),
    refuse: (e: unknown) => held.shift()!.fail(e),
    baseRev: () => (post.mock.lastCall![1] as { base_rev: number }).base_rev,
    idle: () => vi.waitFor(() => expect(screen.getByRole('button', { name: 'Summarize' })).toHaveProperty('disabled', false)),
  };
}

afterEach(() => vi.restoreAllMocks());

it('shows a newer summary that arrives while the save is being answered', async () => {
  const p = open();
  await p.type('First');
  await p.press('Save');
  p.chat.summary.applySummary(summary(1, 'First'));
  p.answer(summary(1, 'First'));
  await Promise.resolve();
  p.chat.summary.applySummary(summary(2, 'Newer'));
  await p.idle();
  await vi.waitFor(() => expect(p.box.value).toBe('Newer'));
});

it('shows a newer summary that arrives before the answer', async () => {
  const p = open();
  await p.type('First');
  await p.press('Save');
  p.chat.summary.applySummary(summary(2, 'Newer'));
  p.answer(summary(1, 'First'));
  await p.idle();
  await vi.waitFor(() => expect(p.box.value).toBe('Newer'));
  expect(p.chat.summary.summary?.rev).toBe(2);
});

it('keeps text typed during the save and sends it on the revision it started from', async () => {
  const p = open();
  await p.type('First');
  await p.press('Save');
  await p.type('First, and more');
  p.chat.summary.applySummary(summary(2, 'Newer'));
  p.answer(summary(1, 'First'));
  await p.idle();
  expect(p.box.value).toBe('First, and more');
  await p.press('Save');
  expect(p.baseRev()).toBe(1);
});

it('saves over the summary the conflict showed, not one that came after it', async () => {
  const p = open();
  await p.type('Mine');
  await p.press('Save');
  p.refuse(new ApiError(409, { error: 'conflict', message: 'Changed elsewhere.', outcome: 'not_applied', current: summary(1, 'Theirs') }));
  await p.idle();
  p.chat.summary.applySummary(summary(2, 'Later still'));
  await tick();
  await p.press('Save mine over it');
  expect(p.baseRev()).toBe(1);
});

it('text typed before Clear is saved on the cleared summary, also when its event came first', async () => {
  for (const eventFirst of [false, true]) {
    const p = open(summary(1, 'Old'));
    await p.type('Mine');
    await p.press('Clear');
    const cleared = { ...summary(2, 'Old'), cleared: true };
    if (eventFirst) {
      p.chat.summary.applySummary(cleared);
      await tick();
    }
    p.answer(cleared);
    await p.idle();
    expect(p.box.value).toBe('Mine');
    await p.press('Save');
    expect(p.baseRev()).toBe(2);
    cleanup();
  }
});

it('text typed before another tab saved is still a conflict after Clear', async () => {
  const p = open(summary(1, 'Old'));
  await p.type('Mine');
  p.chat.summary.applySummary(summary(2, 'Theirs'));
  await tick();
  await p.press('Clear');
  p.answer({ ...summary(3, 'Theirs'), cleared: true });
  await p.idle();
  expect(p.box.value).toBe('Mine');
  await p.press('Save');
  expect(p.baseRev()).toBe(1);
});

it('a summary another tab saved during Clear is shown, or a conflict for typed text', async () => {
  for (const typed of [false, true]) {
    const p = open(summary(1, 'Old'));
    if (typed) await p.type('Mine');
    await p.press('Clear');
    p.chat.summary.applySummary(summary(3, 'Theirs'));
    await tick();
    p.answer({ ...summary(2, 'Old'), cleared: true });
    await p.idle();
    expect(p.box.value).toBe(typed ? 'Mine' : 'Theirs');
    if (!typed) await p.type('Theirs, changed');
    await p.press('Save');
    expect(p.baseRev()).toBe(typed ? 2 : 3);
    cleanup();
  }
});

it('an older answer does not bring back that the summary is switched off', async () => {
  const chat = new ChatState(1);
  const held: ((v: unknown) => void)[] = [];
  vi.spyOn(http, 'get').mockImplementation(((path: string) =>
    path.endsWith('/draft') ? Promise.resolve({ generation: null }) : new Promise((ok) => held.push(ok))) as never);
  const loads = [chat.summary.load(), chat.summary.load()];
  held[1]!({ summary: null, switched_off: false, auto_when_off: false, save_confirms: true });
  held[0]!({ summary: null, switched_off: true, auto_when_off: true, save_confirms: false });
  await Promise.all(loads);
  expect([chat.summary.loaded, chat.summary.switchedOff, chat.summary.autoWhenOff, chat.summary.saveConfirms]).toEqual([true, false, false, true]);
});

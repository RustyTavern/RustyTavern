// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// Another tab's summary must be shown, or be a conflict, however its event
// falls against this tab's own save (#622, #624).
import 'fake-indexeddb/auto';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { ApiError, http } from '../../lib/api/http';
import type { StoredSummary } from '../../lib/api/types';
import { ChatState } from '../../lib/chat/chat.svelte';
import SummaryPanel from './SummaryPanel.svelte';

const summary = (rev: number, content: string) =>
  ({ chat_id: 1, rev, content, last_message_id: 1, cleared: false, source: 'manual' }) as unknown as StoredSummary;

function open() {
  const chat = new ChatState(1);
  chat.head = 1;
  chat.summary.loaded = true;
  chat.summary.open = true;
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

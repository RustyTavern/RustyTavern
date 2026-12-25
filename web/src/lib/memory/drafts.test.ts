// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import 'fake-indexeddb/auto';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { http, NetworkError } from '../api/http';
import type { FullMemoryBook, Generation, GenerationText, MemoryDraft } from '../api/types';
import { ChatState } from '../chat/chat.svelte';
import { bookOptions, DraftEdit, stage } from './drafts.svelte';

let stored: MemoryDraft[] = [];
let asked = 0;
const draft = (id: number, status: string, content = '', output = content) =>
  ({ generation: { id, status, output, error: null } as unknown as Generation, range: { first: 1, last: 2 }, messages: 2, sources: [], topic: null, facts: null, book_id: null, title: 'Gate', content, keywords: ['a', 'b'], cut: false }) as MemoryDraft;

beforeEach(() => {
  localStorage.clear();
  stored = [];
  asked = 0;
  vi.spyOn(http, 'get').mockImplementation((async () => (asked++, structuredClone(stored))) as never);
});
afterEach(() => vi.restoreAllMocks());

it('calls for the user while a draft waits, and for a failed one until the panel showed it', async () => {
  expect([draft(1, 'queued'), draft(1, 'running'), draft(1, 'error', 'Half.'), draft(1, 'done')].map(stage)).toEqual(['waiting', 'writing', 'review', 'failed']);
  const m = new ChatState(1).memories;
  stored = [draft(1, 'running')];
  await m.load();
  expect(m.attention).toBeNull();
  stored = [draft(2, 'error')];
  await m.load();
  expect([m.attention, m.newest]).toEqual(['failed', 2]);
  await m.show();
  expect(m.attention).toBeNull();
  const reloaded = new ChatState(1).memories;
  stored = [draft(2, 'error'), draft(3, 'done', 'They met.')];
  await reloaded.load();
  expect([reloaded.attention, reloaded.waiting, reloaded.newest]).toEqual(['draft', 1, 3]);
});

it('adds the text as it is written and asks again only when a piece is missing', async () => {
  const m = new ChatState(1).memories;
  stored = [draft(1, 'running', '', 'Zoë')];
  await m.load();
  const piece = (offset: number, text: string, kind = 'text') => m.applyText({ id: 1, chat_id: 1, message_id: null, kind, offset, text } as GenerationText);
  piece(4, ' met');
  piece(0, 'Zoë');
  piece(9, 'hm', 'reasoning');
  expect(m.list[0]!.generation.output).toBe('Zoë met');
  expect(asked).toBe(1);
  piece(20, 'late');
  await m.load();
  expect(asked).toBeGreaterThan(1);
});

it('a change while the list is on its way is asked for again', async () => {
  const m = new ChatState(1).memories;
  stored = [draft(1, 'running')];
  const first = m.load();
  stored = [draft(1, 'done', 'They met.')];
  await Promise.all([first, m.load()]);
  expect(m.waiting).toBe(1);
});

it('trying again after a lost answer is the same request, a new one is not', async () => {
  const sent: string[] = [];
  let lost = true;
  vi.spyOn(http, 'post').mockImplementation((async (_: string, body: { op_id: string }) => {
    sent.push(body.op_id);
    if (lost) throw new NetworkError('gone');
    return {};
  }) as never);
  const m = new ChatState(1).memories;
  await expect(m.start({ first: 1, last: 2 }, null)).rejects.toThrow();
  lost = false;
  await m.start({ first: 1, last: 2 }, null);
  await m.start({ first: 1, last: 2 }, null);
  expect(sent[1]).toBe(sent[0]);
  expect(sent[2]).not.toBe(sent[0]);
});

it('keeps changes to a draft on this device until it is done with', async () => {
  const e = new DraftEdit(draft(7, 'done', 'They met.'));
  await e.restore();
  expect(e.dirty).toBe(false);
  e.content = 'They met at dawn.';
  e.mode = 'keyword';
  e.keep();
  e.close();
  await vi.waitFor(async () => {
    const again = new DraftEdit(draft(7, 'done', 'They met.'));
    await again.restore();
    expect(again.body({ changed: false, overlap: true })).toEqual({
      title: 'Gate', content: 'They met at dawn.', keywords: ['a', 'b'], mode: 'keyword', book_id: null, base_rev: null, changed_ok: false, overlap_ok: true,
    });
    again.forget();
  });
  await vi.waitFor(async () => {
    const fresh = new DraftEdit(draft(7, 'done', 'They met.'));
    await fresh.restore();
    expect(fresh.dirty).toBe(false);
  });
});

it('offers the chat’s own book first, also before there is one', () => {
  const book = (id: number, scope: string, name: string) => ({ book: { id, scope, name }, memories: [] }) as unknown as FullMemoryBook;
  const others = [book(3, 'character:9', 'Mira')];
  expect(bookOptions(others, 1, 'Own')).toEqual([{ value: '', label: 'Own' }, { value: '3', label: 'Mira' }]);
  expect(bookOptions([book(1, 'chat:1', 'Scenes'), book(2, 'chat:1', 'More'), ...others], 1, 'Own').map((o) => o.label)).toEqual(['Scenes', 'More', 'Mira']);
});

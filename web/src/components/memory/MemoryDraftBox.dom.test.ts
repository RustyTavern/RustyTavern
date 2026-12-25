// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// A draft whose end is missing says so, because a saved memory stands in for
// its messages (MEM-02).
import 'fake-indexeddb/auto';
import { render, screen } from '@testing-library/svelte';
import { afterAll, beforeAll, expect, it, vi } from 'vitest';
import type { FullMemoryBook, MemoryDraft } from '../../lib/api/types';
import { ChatState } from '../../lib/chat/chat.svelte';
import MemoryDraftBox from './MemoryDraftBox.svelte';

// jsdom has none.
beforeAll(() => void vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} }));
afterAll(() => void vi.unstubAllGlobals());

const shown = (status: string, over: Partial<MemoryDraft> = {}, error: string | null = null, books: FullMemoryBook[] = []) => {
  const draft = {
    generation: { id: 1, status, output: '', error }, range: { first: 1, last: 2 }, messages: 2, sources: [], topic: null, book_id: null, title: '', content: 'They met.', keywords: [], cut: false, ...over,
  } as unknown as MemoryDraft;
  const { unmount } = render(MemoryDraftBox, { chat: new ChatState(1), draft, books, messages: null });
  const text = screen.getByTestId('memory-draft').textContent;
  unmount();
  return text;
};

it('says why the end of a draft is missing', () => {
  expect(shown('done')).not.toContain('missing');
  expect(shown('interrupted')).toContain('The server stopped while this was being written');
  expect(shown('done', { cut: true })).toContain('reached its length limit');
  expect(shown('cancelled', { cut: false })).toContain('Stopped.');
  expect(shown('error', {}, 'No route.')).toContain('It ended early: No route.');
});

it('says what happened when there is no text at all', () => {
  expect(shown('interrupted', { content: '' })).toContain('The server stopped before anything was written.');
  expect(shown('done', { content: '' })).toContain('The model answered with no text.');
});

it('says what an update of a topic changes, and when there is nothing to save', () => {
  const topic = { name: 'The oath', entry_id: 7, left: 0, nothing: false };
  const over = { range: null, sources: [{ id: 3, rev: 1, turned_off: false }], book_id: 2, content: 'They broke it.' };
  const books = [{ book: { id: 2, scope: 'chat:1', name: 'Scenes' }, memories: [{ id: 7, kind: 'topic', rev: 4, title: 'The oath', content: 'They swore it.', made_from: [] }] }] as unknown as FullMemoryBook[];
  const update = shown('done', { ...over, topic }, null, books);
  expect(update).toContain('Update of The oath · 1 memory read');
  expect(update).toContain('They sworebroke it.');
  expect(update).not.toContain('Keywords');
  expect(shown('done', { ...over, topic: { ...topic, left: 2 } }, null, books)).toContain('2 memories did not fit and are left for the next update.');
  expect(shown('done', { ...over, topic })).toContain('The entry this updates was deleted or moved.');
  const nothing = shown('done', { ...over, content: '', topic: { ...topic, nothing: true, left: 2 } }, null, books);
  expect(nothing).toContain('The 1 memory read says nothing about "The oath". Nothing is saved.');
  expect(nothing).toContain('Read the next ones');
  expect(nothing).not.toContain('Save memory');
});

// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// A draft whose end is missing says so, because a saved memory stands in for
// its messages (MEM-02).
import 'fake-indexeddb/auto';
import { render, screen } from '@testing-library/svelte';
import { afterAll, beforeAll, expect, it, vi } from 'vitest';
import type { MemoryDraft } from '../../lib/api/types';
import { ChatState } from '../../lib/chat/chat.svelte';
import MemoryDraftBox from './MemoryDraftBox.svelte';

// jsdom has none.
beforeAll(() => void vi.stubGlobal('ResizeObserver', class { observe() {} disconnect() {} }));
afterAll(() => void vi.unstubAllGlobals());

const shown = (status: string, over: Partial<MemoryDraft> = {}, error: string | null = null) => {
  const draft = {
    generation: { id: 1, status, output: '', error }, range: { first: 1, last: 2 }, messages: 2, sources: [], book_id: null, title: '', content: 'They met.', keywords: [], cut: false, ...over,
  } as unknown as MemoryDraft;
  const { unmount } = render(MemoryDraftBox, { chat: new ChatState(1), draft, books: [], messages: null });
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

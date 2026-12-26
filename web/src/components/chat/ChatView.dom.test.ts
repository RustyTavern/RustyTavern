// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// An open chat with a summary loaded it again and again, forever (#919).
import 'fake-indexeddb/auto';
import { render } from '@testing-library/svelte';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import { http } from '../../lib/api/http';
import ChatView from './ChatView.svelte';

beforeAll(() => {
  window.matchMedia ??= (() => ({ matches: false })) as never;
  window.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as never;
});

afterEach(() => vi.restoreAllMocks());

it('asks for the summary of an open chat once, not in a loop', async () => {
  let summaryGets = 0;
  vi.spyOn(http, 'get').mockImplementation(((path: string) => {
    if (path.endsWith('/summary')) {
      summaryGets++;
      return Promise.resolve({
        summary: { chat_id: 7, rev: 1, content: 'So far.', last_message_id: 1, cleared: false, source: 'manual' },
      });
    }
    if (path.endsWith('/draft')) return Promise.resolve({ generation: null });
    if (/\/api\/chats\/7$/.test(path.split('?')[0]!))
      return Promise.resolve({ title: 'T', rev: 1, head_message_id: null, members: [], messages: [], has_more: false, user_name: 'You', kind: 'solo', group_id: null });
    return Promise.resolve([]);
  }) as never);
  render(ChatView, { id: 7, active: true });
  await new Promise((r) => setTimeout(r, 300));
  expect(summaryGets).toBe(1);
});

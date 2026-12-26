// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// The chat menu shows the way to a summary that needs someone (#820).
import 'fake-indexeddb/auto';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { http } from '../../lib/api/http';
import type { Generation } from '../../lib/api/types';
import { ChatState } from '../../lib/chat/chat.svelte';
import ChatMenu from './ChatMenu.svelte';

// ExpandBox in the summary panel measures its box with a ResizeObserver, which jsdom lacks.
globalThis.ResizeObserver ??= class { observe() {} disconnect() {} } as unknown as typeof ResizeObserver;

const job = (id: number, over: Partial<Generation>) =>
  ({ id, rev: 1, status: 'done', draft: null, error: null, output: '', ...over }) as unknown as Generation;
const label = () => screen.getByRole('button', { name: /^Chat menu/ }).getAttribute('aria-label');
const dot = () => screen.queryByTestId('summary-dot') !== null;

/** What the server answers for the draft. */
let stored: Generation | null = null;

beforeEach(() => {
  localStorage.clear();
  stored = null;
  vi.spyOn(http, 'get').mockImplementation((async (path: string) => {
    if (path.endsWith('/summary/draft')) return { generation: stored };
    if (path.endsWith('/summary')) return { summary: null };
    return path.endsWith('/persona') ? null : [];
  }) as never);
});
afterEach(() => vi.restoreAllMocks());

it('marks a waiting draft until it is dealt with, dismissed or not', async () => {
  const chat = new ChatState(1);
  render(ChatMenu, { chat });
  expect(dot()).toBe(false);
  chat.summary.applyJob(job(1, { draft: 'open' }));
  chat.summary.dismissed = 1;
  await tick();
  expect(dot()).toBe(true);
  expect(label()).toBe('Chat menu, a summary draft is waiting for review');
  await fireEvent.click(screen.getByRole('button', { name: /^Chat menu/ }));
  expect(screen.getByRole('menuitem', { name: /^Summary…/ }).textContent).toContain('Draft to review');
  chat.summary.applyJob(job(1, { rev: 2, draft: 'accepted' }));
  await tick();
  expect(dot()).toBe(false);
  expect(label()).toBe('Chat menu');
});

it('marks a failed update until the panel was opened, also after a reload', async () => {
  const chat = new ChatState(1);
  render(ChatMenu, { chat });
  stored = job(1, { status: 'error', error: 'No room.' });
  chat.summary.applyJob(stored);
  await tick();
  expect(label()).toBe('Chat menu, the last summary update failed');
  await chat.summary.show();
  chat.summary.open = false;
  await tick();
  expect(dot()).toBe(false);
  const reloaded = new ChatState(1);
  await reloaded.summary.load();
  expect(reloaded.summary.attention).toBeNull();
  reloaded.summary.applyJob(job(2, { status: 'error', error: 'No room.' }));
  expect(reloaded.summary.attention).toBe('failed');
});

it('an answer that was on its way does not bring back a draft dealt with meanwhile', async () => {
  const chat = new ChatState(1);
  chat.summary.applyJob(job(1, { draft: 'open' }));
  stored = job(1, { draft: 'open' });
  const loading = chat.summary.load();
  chat.summary.applyJob(job(1, { rev: 2, draft: 'discarded' }));
  await loading;
  expect(chat.summary.attention).toBeNull();
});

// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
// The chat says when a summary needs someone (#814).
import 'fake-indexeddb/auto';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it } from 'vitest';
import type { Generation } from '../../lib/api/types';
import { ChatState } from '../../lib/chat/chat.svelte';
import SummaryNotice from './SummaryNotice.svelte';

const job = (id: number, over: Partial<Generation>) =>
  ({ id, rev: 1, status: 'done', draft: null, error: null, output: '', ...over }) as unknown as Generation;
const notice = () => screen.queryByTestId('summary-notice')?.textContent ?? null;

it('shows a waiting draft and a failed update, not a running one', async () => {
  const chat = new ChatState(1);
  render(SummaryNotice, { chat });
  expect(notice()).toBeNull();
  chat.summary.applyJob(job(1, { status: 'running' }));
  await Promise.resolve();
  expect(notice()).toBeNull();
  chat.summary.applyJob(job(1, { rev: 2, draft: 'open' }));
  await Promise.resolve();
  expect(notice()).toContain('waiting for your review');
  chat.summary.applyJob(job(2, { status: 'error', error: 'No room.' }));
  await Promise.resolve();
  expect(notice()).toContain('The last summary update failed.');
});

it('stays dismissed when drawn again, until the next job', async () => {
  const chat = new ChatState(1);
  chat.summary.applyJob(job(1, { draft: 'open' }));
  const first = render(SummaryNotice, { chat });
  await fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
  expect(notice()).toBeNull();
  first.unmount();
  render(SummaryNotice, { chat });
  expect(notice()).toBeNull();
  chat.summary.applyJob(job(2, { draft: 'open' }));
  await Promise.resolve();
  expect(notice()).toContain('waiting for your review');
});

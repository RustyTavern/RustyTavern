// SPDX-License-Identifier: AGPL-3.0-or-later
// @vitest-environment jsdom
import 'fake-indexeddb/auto';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { beforeAll, expect, it, vi } from 'vitest';
import { flushAll, loadDraft } from '../../lib/chat/drafts';
import QuestionCard from './QuestionCard.svelte';

beforeAll(() => {
  window.matchMedia ??= (() => ({ matches: false })) as never;
});

const props = (step: number, onanswer: (t: string | null) => Promise<boolean>) => ({
  step,
  question: { text: 'Which door?', choices: ['Left', 'Right'] },
  open: true,
  answer: null,
  busy: false,
  onanswer,
});

it('answers with a choice, other words, or none', async () => {
  const onanswer = vi.fn(async () => true);
  render(QuestionCard, props(1, onanswer));
  await fireEvent.click(screen.getByRole('button', { name: 'Right' }));
  const box = screen.getByRole('textbox', { name: 'Your answer' });
  await fireEvent.keyDown(box, { key: 'Enter' });
  await fireEvent.input(box, { target: { value: 'The window' } });
  await fireEvent.keyDown(box, { key: 'Enter', shiftKey: true });
  await fireEvent.keyDown(box, { key: 'Enter' });
  await fireEvent.click(screen.getByRole('button', { name: 'Skip' }));
  expect(onanswer.mock.calls).toEqual([['Right'], ['The window'], [null]]);
});

it('keeps what was typed when the answer does not arrive', async () => {
  const first = render(QuestionCard, props(2, async () => false));
  await fireEvent.input(screen.getByRole('textbox'), { target: { value: 'The window' } });
  await fireEvent.click(screen.getByRole('button', { name: 'Answer' }));
  flushAll();
  await vi.waitFor(async () => expect(await loadDraft('answer:2')).toBe('The window'));
  first.unmount();
  render(QuestionCard, props(2, async () => true));
  await vi.waitFor(() => expect((screen.getByRole('textbox') as HTMLTextAreaElement).value).toBe('The window'));
});

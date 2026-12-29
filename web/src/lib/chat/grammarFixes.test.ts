// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, expect, it, vi } from 'vitest';
import { ApiError, http } from '../api/http';
import type { HeldFix, Message } from '../api/types';
import type { ChatState } from './chat.svelte';
import { GrammarFixes } from './grammarFixes.svelte';

const fix: HeldFix = { generation_id: 3, message_id: 7, before: 'a', after: 'b', why: '' };
const m = { id: 7, rev: 2 } as Message;

afterEach(() => vi.restoreAllMocks());

function fixes() {
  const replaceMessage = vi.fn();
  vi.spyOn(http, 'get').mockResolvedValue([]);
  return { replaceMessage, all: new GrammarFixes({ id: 1, replaceMessage } as unknown as ChatState) };
}

it('says whether a rejected fix was accepted elsewhere first', async () => {
  const { all } = fixes();
  const post = vi.spyOn(http, 'post');
  post.mockResolvedValueOnce({ repair: { message_id: 7, changed: null, held: true } });
  expect(await all.reject(fix)).toBe(true);
  post.mockResolvedValueOnce({ repair: { message_id: 7, changed: true, held: true } });
  expect(await all.reject(fix)).toBe(false);
});

it('explains a fix that is gone, and shows a reply that changed', async () => {
  const { all, replaceMessage } = fixes();
  const post = vi.spyOn(http, 'post');
  post.mockRejectedValueOnce(new ApiError(404, { error: 'not_found', message: 'Generation 3 was not found.', outcome: 'not_applied', details: {} }));
  await expect(all.accept(fix, m)).rejects.toThrow('no longer there');
  expect(replaceMessage).not.toHaveBeenCalled();
  expect(http.get).toHaveBeenCalled();
});

it('sends the same request again after a lost answer', async () => {
  const { all } = fixes();
  const post = vi.spyOn(http, 'post').mockRejectedValueOnce(new Error('offline')).mockResolvedValue({ message: m });
  await expect(all.accept(fix, m)).rejects.toThrow('offline');
  await all.accept(fix, m);
  const ops = post.mock.calls.map((c) => (c[1] as { op_id: string }).op_id);
  expect(ops[0]).toBe(ops[1]);
});

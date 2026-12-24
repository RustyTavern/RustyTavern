// @vitest-environment jsdom
// SPDX-License-Identifier: AGPL-3.0-or-later
import { beforeEach, afterEach, describe, expect, it, vi } from 'vitest';
import type { Event } from './api/types';
import { app } from './app.svelte';
import type { ChatRow } from './chat/chatList';
import { unread } from './chat/unread.svelte';

let seq = 0;

/** What the page does with a "reply finished" event, live or missed. */
function finished(chatId: number, over: Record<string, unknown> = {}): void {
  seq += 1;
  const generation = { id: seq, chat_id: chatId, character_id: null, kind: 'new', status: 'done', output: 'Hello.', ...over };
  (app as unknown as { onEvent(e: Event): void }).onEvent({ seq, kind: 'generation', target: `generation:${seq}`, payload: { op: 'finished', generation } } as unknown as Event);
}

const texts = () => app.toasts.map((x) => x.text);

beforeEach(() => {
  vi.useFakeTimers();
  app.toasts = [];
  app.chats = [
    { id: 1, title: 'Harbor Lights' },
    { id: 2, title: 'Night Train' },
    { id: 3, title: 'Old Mill' },
  ] as ChatRow[];
  unread.retain(() => false);
  unread.pageVisible = true;
});

afterEach(() => vi.useRealTimers());

describe('the new reply notice (#736)', () => {
  it('names the chat and opens it', () => {
    finished(1);
    expect(texts()).toEqual(['New reply in Harbor Lights']);
    const open = vi.spyOn(app, 'open').mockImplementation(() => undefined);
    app.toasts[0]!.action!.run();
    expect(open).toHaveBeenCalledWith({ kind: 'chat', id: 1 });
    open.mockRestore();
  });

  it('shows once for many replies in one chat', () => {
    for (let i = 0; i < 20; i++) finished(1);
    expect(texts()).toEqual(['New reply in Harbor Lights']);
  });

  it('counts the chats when several have replies, and marks each unread', () => {
    for (const id of [1, 2, 1, 3, 3, 2, 1]) finished(id);
    expect(texts()).toEqual(['New replies in 3 chats']);
    expect([...unread.ids].sort()).toEqual([1, 2, 3]);
  });

  it('leaves out a chat that was opened meanwhile', () => {
    finished(1);
    unread.clear(1);
    finished(2);
    expect(texts()).toEqual(['New reply in Night Train']);
  });

  it('starts over once the notice is gone, and keeps other notices', () => {
    finished(1);
    vi.advanceTimersByTime(8000);
    expect(texts()).toEqual([]);
    app.toast('Saved.');
    finished(2);
    expect(texts()).toEqual(['Saved.', 'New reply in Night Train']);
  });
});

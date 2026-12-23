// SPDX-License-Identifier: AGPL-3.0-or-later

// Removing alternate replies and bringing them back (CHAT-10). The server
// keeps removed ones in the message's trash, so each removal can be undone.

import { app, errText } from '../app.svelte';
import { ApiError, http, newOpId } from '../api/http';
import type { Changed, Message, RestoreSwipes, SwipeOp, SwipesRemoved } from '../api/types';
import { t } from '../i18n/index.svelte';
import { outbox } from '../sync/outbox';
import type { ChatState } from './chat.svelte';

function show(chat: ChatState, message: Message): void {
  // No revision: the chat's own event for this change brings it.
  chat.applyEvent({ op: 'message_changed', chat_id: chat.id, head: chat.head, message }, undefined);
}

async function send<T extends Changed>(chat: ChatState, m: Message, what: string, body: SwipeOp | RestoreSwipes, label: string): Promise<T | null> {
  try {
    const c = await outbox.send<T>(chat.lane, { path: `/api/messages/${m.id}/swipes/${what}`, body: { ...body }, label });
    show(chat, c.message);
    return c;
  } catch (e) {
    app.toast(errText(e), 'error');
    // Changed elsewhere first: show what it is now, so the next try works.
    if (e instanceof ApiError && e.code === 'conflict') {
      await http.get<Message>(`/api/messages/${m.id}`).then((fresh) => show(chat, fresh)).catch(() => undefined);
    }
    return null;
  }
}

/** Puts removed alternates back where they were. */
export async function restoreSwipes(chat: ChatState, m: Message, ids: number[]): Promise<void> {
  await send<Changed>(chat, m, 'restore', { op_id: newOpId(), base_rev: m.rev, ids }, 'Restore swipes');
}

async function remove(chat: ChatState, m: Message, what: 'keep' | 'delete', index: number): Promise<void> {
  const done = await send<SwipesRemoved>(chat, m, what, { op_id: newOpId(), base_rev: m.rev, index }, 'Remove swipes');
  if (!done) return;
  app.toast(t('terms.swipe.removed', { count: done.removed.length }), 'info', {
    label: t('common.action.undo'),
    // The message may have changed since, so undo from what it is now.
    run: () => void restoreSwipes(chat, chat.messages.find((x) => x.id === m.id) ?? done.message, done.removed),
  });
}

/** Keeps only this alternate and shows it. */
export const keepSwipe = (chat: ChatState, m: Message, index: number) => remove(chat, m, 'keep', index);

export const removeSwipe = (chat: ChatState, m: Message, index: number) => remove(chat, m, 'delete', index);

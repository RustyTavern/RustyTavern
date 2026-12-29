// SPDX-License-Identifier: AGPL-3.0-or-later
// Repairing the grammar of replies (AST-09). Each reply is a job of its own;
// the server saves a repair as an edit. This says which messages can be
// repaired.

import type { HeldFix, Message } from '../api/types';
import { type ChatState, textOf } from './chat.svelte';
import { queue } from './generation.svelte';

/** The most messages one request takes, `MAX_REPLIES` in crates/rt-engine/src/grammar.rs. */
export const MAX_FIXES = 200;

export function beingFixed(m: Message): boolean {
  return queue.items.some((g) => g.repair?.message_id === m.id);
}

/** `mine` takes messages of the user too. */
export function canFix(m: Message, mine = false): boolean {
  return (m.author_kind === 'character' || (mine && m.author_kind === 'user')) && m.status !== 'streaming' && m.status !== 'queued' && textOf(m).trim() !== '' && !beingFixed(m);
}

/** What to fix among messages picked by number, and how many of them cannot be. Messages of the user count only with `mine`. */
export function fixable(picked: Message[], mine: boolean): { fix: Message[]; skipped: number } {
  const meant = picked.filter((m) => mine || m.author_kind !== 'user');
  const fix = meant.filter((m) => !m.hidden && canFix(m, mine));
  return { fix, skipped: meant.length - fix.length };
}

/** How many messages of this chat are being fixed or wait for it. */
export function fixesLeft(chatId: number): number {
  return queue.items.filter((g) => g.chat_id === chatId && !!g.repair).length;
}

/** The fix that waits for the user's word, as long as the reply still shows the text it was made from. */
export function heldFix(chat: Pick<ChatState, 'fixes'>, m: Message): HeldFix | null {
  if (beingFixed(m)) return null;
  return chat.fixes.list.filter((f) => f.message_id === m.id && f.before === textOf(m)).at(-1) ?? null;
}

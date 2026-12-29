// SPDX-License-Identifier: AGPL-3.0-or-later
// Repairing the grammar of replies (AST-09). Each reply is a job of its own;
// the server saves a repair as an edit. This says which replies can be
// repaired.

import type { HeldFix, Message } from '../api/types';
import { type ChatState, textOf } from './chat.svelte';
import { queue } from './generation.svelte';

export function beingFixed(m: Message): boolean {
  return queue.items.some((g) => g.repair?.message_id === m.id);
}

export function canFix(m: Message): boolean {
  return m.author_kind === 'character' && m.status !== 'streaming' && m.status !== 'queued' && textOf(m).trim() !== '' && !beingFixed(m);
}

/** The fix that waits for the user's word, as long as the reply still shows the text it was made from. */
export function heldFix(chat: Pick<ChatState, 'fixes'>, m: Message): HeldFix | null {
  if (beingFixed(m)) return null;
  return chat.fixes.list.filter((f) => f.message_id === m.id && f.before === textOf(m)).at(-1) ?? null;
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Repairing the grammar of replies (AST-09). Each reply is a job of its own;
// the server saves a repair as an edit. This says which replies can be
// repaired.

import type { Message } from '../api/types';
import { textOf } from './chat.svelte';
import { queue } from './generation.svelte';

export function beingFixed(m: Message): boolean {
  return queue.items.some((g) => g.repair?.message_id === m.id);
}

export function canFix(m: Message): boolean {
  return m.author_kind === 'character' && m.status !== 'streaming' && m.status !== 'queued' && textOf(m).trim() !== '' && !beingFixed(m);
}

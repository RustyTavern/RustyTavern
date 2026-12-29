// SPDX-License-Identifier: AGPL-3.0-or-later
// Tells the user once when the last repair of a chat's replies has ended
// (AST-09). Apart from grammar.svelte.ts, because the app needs it before
// any chat can be loaded.

import type { Generation, GenerationEvent } from '../api/types';
import { t } from '../i18n/index.svelte';
import { queue } from './generation.svelte';

interface Tally {
  fixed: number;
  same: number;
  held: number;
  skipped: number;
  failed: number;
  error: string;
}

export class GrammarNotice {
  /** Repairs that ended while others in the chat still wait or run. */
  private chats = new Map<number, Tally>();

  constructor(
    private readonly toast: (text: string, kind: 'info' | 'error') => void,
    private readonly left: (chatId: number) => boolean = (id) => queue.items.some((g) => g.chat_id === id && !!g.repair),
  ) {}

  private tally(chatId: number): Tally {
    return this.chats.get(chatId) ?? { fixed: 0, same: 0, held: 0, skipped: 0, failed: 0, error: '' };
  }

  /** Messages left out of the repairs about to be asked for; less than 0 takes them back when the request was refused. */
  skip(chatId: number, count: number): void {
    const all = this.tally(chatId);
    // An earlier batch may have ended in between, and its notice said them.
    all.skipped = Math.max(0, all.skipped + count);
    this.chats.set(chatId, all);
  }

  /** Call it after the queue has heard the event. */
  apply({ op, generation: g }: GenerationEvent): void {
    if (op !== 'finished' || g.chat_id === null || !g.repair) return;
    const all = this.tally(g.chat_id);
    count(all, g);
    if (this.left(g.chat_id)) {
      this.chats.set(g.chat_id, all);
      return;
    }
    this.chats.delete(g.chat_id);
    const text = say(all);
    if (text) this.toast(text, all.failed ? 'error' : 'info');
  }
}

/** One that was stopped needs no word: the user stopped it. */
function count(all: Tally, g: Generation): void {
  if (g.status === 'error') {
    all.failed += 1;
    all.error = g.error ?? '';
  } else if (g.status === 'done') {
    if (g.repair?.held) all.held += 1;
    else if (g.repair?.changed) all.fixed += 1;
    else all.same += 1;
  }
}

function say(all: Tally): string {
  // All of them were stopped.
  if (!all.fixed && !all.same && !all.held && !all.failed) return '';
  const parts: string[] = [];
  if (all.fixed) parts.push(t('chat.grammar.fixed', { count: all.fixed }));
  if (all.same) parts.push(t('chat.grammar.same', { count: all.same }));
  if (all.held) parts.push(t('chat.grammar.held', { count: all.held }));
  if (all.failed === 1) parts.push(all.error);
  else if (all.failed) parts.push(t('chat.grammar.failed', { count: all.failed, error: all.error }));
  if (all.skipped) parts.push(t('chat.grammar.skipped', { count: all.skipped }));
  return parts.join(' ');
}

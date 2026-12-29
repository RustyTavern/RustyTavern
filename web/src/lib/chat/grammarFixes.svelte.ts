// SPDX-License-Identifier: AGPL-3.0-or-later
// The grammar fixes of one chat that changed too much to be saved without
// asking (#988). They live on the server until each is accepted or rejected;
// this mirrors them and sends operations.

import { ApiError, http, newOpId } from '../api/http';
import type { AcceptFix, Changed, Generation, HeldFix, Message } from '../api/types';
import { t } from '../i18n/index.svelte';
import type { ChatState } from './chat.svelte';

export class GrammarFixes {
  list = $state<HeldFix[]>([]);
  private loading: Promise<void> | null = null;
  private stale = false;
  /** The last request sent, so trying it again after a lost answer is not a second one. */
  private tried = { what: '', op_id: '' };

  // The chat builds this before its own id is set, so nothing here may read it.
  constructor(private readonly chat: ChatState) {}

  /** Resolves once the list shows everything stored before the call. */
  load(): Promise<void> {
    this.stale = true;
    this.loading ??= this.fetch().finally(() => (this.loading = null));
    return this.loading;
  }

  private async fetch(): Promise<void> {
    while (this.stale) {
      this.stale = false;
      try {
        this.list = await http.get<HeldFix[]>(`/api/chats/${this.chat.id}/grammar-fixes`);
      } catch {
        // The chat works without it, and the next change asks again.
      }
    }
  }

  private async post<T>(path: string, body: Record<string, unknown>): Promise<T> {
    const what = JSON.stringify([path, body]);
    if (this.tried.what !== what) this.tried = { what, op_id: newOpId() };
    const answer = await http.post<T>(path, { op_id: this.tried.op_id, ...body }).catch((e: unknown) => {
      // It waited too long and was cleaned up, or its reply was deleted.
      throw e instanceof ApiError && e.code === 'not_found' ? new Error(t('chat.grammar.review.gone')) : e;
    });
    this.tried = { what: '', op_id: '' };
    return answer;
  }

  /** Saves the fix as an edit of the reply on screen. */
  async accept(fix: HeldFix, m: Message): Promise<void> {
    try {
      const c = await this.post<Changed>(`/api/grammar-fixes/${fix.generation_id}/accept`, { base_rev: m.rev } satisfies Omit<AcceptFix, 'op_id'>);
      this.chat.replaceMessage(c.message);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'conflict' && e.current) {
        this.chat.replaceMessage(e.current as Message);
        throw new Error(t('chat.grammar.review.changed'));
      }
      throw e;
    } finally {
      // Another device may have settled it first.
      await this.load();
    }
  }

  /** Stops every fix that waits or runs in this chat. What was fixed stays fixed. */
  async stop(): Promise<void> {
    // Stopping twice does no harm, so each press is a request of its own.
    await http.post(`/api/chats/${this.chat.id}/grammar-fixes/stop`, { op_id: newOpId() });
  }

  /** Drops the fix. The reply stays as it is. False when it was accepted before, on another device. */
  async reject(fix: HeldFix): Promise<boolean> {
    try {
      const g = await this.post<Generation>(`/api/generations/${fix.generation_id}/used`, {});
      return !g.repair?.changed;
    } finally {
      await this.load();
    }
  }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// Tells the user once when a draft of a summary (#820) or a memory (MEM-02)
// starts waiting for review, whichever chat or page is on screen. One toast covers every chat: a page
// that slept gets all the drafts it missed at once (#736).

import { SvelteMap } from 'svelte/reactivity';
import type { GenerationEvent } from '../api/types';
import { t } from '../i18n/index.svelte';
import { MEMORY_JOBS } from '../memory/drafts.svelte';

/** What an event says about a chat's draft. */
export interface Step {
  /** Its job just ended. */
  ended: boolean;
  /** A draft waits for review. */
  open: boolean;
}

/** One kind of draft: which events are about it, and what the toast says. */
export interface DraftKind {
  read(e: GenerationEvent): Step | null;
  one(title: string): string;
  several(count: number, title: string): string;
}

const ends = (op: GenerationEvent['op']) => op === 'finished' || op === 'interrupted';

export const summaryDrafts: DraftKind = {
  read: ({ op, generation: g }) => (g.kind === 'summary' && (ends(op) || op === 'draft') ? { ended: ends(op), open: g.draft === 'open' } : null),
  one: (title) => t('summary.ready.one', { title }),
  several: (count, title) => t('summary.ready.several', { count, title }),
};

export const memoryDrafts: DraftKind = {
  read: ({ op, generation: g }) => (g.owner === MEMORY_JOBS && (ends(op) || op === 'used') ? { ended: ends(op), open: ends(op) && g.output.trim() !== '' } : null),
  one: (title) => t('memory.ready.one', { title }),
  several: (count, title) => t('memory.ready.several', { count, title }),
};

/**
 * How long a finished job gets to settle. The server says "finished" first
 * and only then, in the same write, that the draft was saved without review
 * or that a stopped catch-up left an earlier part as the draft.
 */
export const SETTLE_MS = 300;

export interface ReadyHost {
  toast(text: string, kind: 'info', action: { label: string; run: () => void }): number;
  dismissToast(id: number): void;
  /** The toast is still on screen. */
  toastShown(id: number): boolean;
  pageVisible(): boolean;
  /** The chat's panel with the draft is on screen. */
  reviewing(chatId: number): boolean;
  chatTitle(chatId: number): string;
  review(chatId: number): void;
}

export class DraftReady {
  /** Chats whose job just ended, with whether it left an open draft. */
  private settling = new SvelteMap<number, boolean>();
  /** Drafts that became ready while the page was hidden. */
  private held = new Set<number>();
  private toast = 0;
  /** The chats the toast stands for, newest last. */
  private chats = $state.raw<number[]>([]);

  constructor(
    private readonly kind: DraftKind,
    private readonly host: ReadyHost,
  ) {
    if (typeof document !== 'undefined') document.addEventListener('visibilitychange', () => this.release());
  }

  apply(e: GenerationEvent): void {
    const chatId = e.generation.chat_id;
    const step = chatId === null ? null : this.kind.read(e);
    if (chatId === null || !step) return;
    if (step.ended) {
      if (!this.settling.has(chatId)) setTimeout(() => this.settled(chatId), SETTLE_MS);
      // Of two that end together, one that failed does not hide the other's draft.
      this.settling.set(chatId, step.open || this.settling.get(chatId) === true);
    } else {
      // Outside the settling time an open draft is one edited in some tab.
      if (this.settling.has(chatId)) this.settling.set(chatId, step.open);
      if (!step.open) this.reviewed(chatId);
    }
  }

  /** The toast speaks for this chat, or is about to, so the chat need not say the same. */
  covers(chatId: number): boolean {
    return this.settling.get(chatId) === true || (this.chats.includes(chatId) && this.host.toastShown(this.toast));
  }

  private settled(chatId: number): void {
    const open = this.settling.get(chatId);
    this.settling.delete(chatId);
    if (!open) return;
    if (this.host.pageVisible()) this.show([chatId]);
    else this.held.add(chatId);
  }

  private release(): void {
    if (this.held.size === 0 || !this.host.pageVisible()) return;
    const ids = [...this.held];
    this.held.clear();
    this.show(ids);
  }

  private show(ids: number[]): void {
    const fresh = ids.filter((id) => !this.host.reviewing(id));
    if (fresh.length === 0) return;
    const before = this.host.toastShown(this.toast) ? this.chats.filter((id) => !fresh.includes(id)) : [];
    this.draw([...before, ...fresh]);
  }

  /** The draft was accepted or discarded, here or elsewhere. */
  private reviewed(chatId: number): void {
    this.held.delete(chatId);
    if (!this.chats.includes(chatId)) return;
    const left = this.chats.filter((id) => id !== chatId);
    if (this.host.toastShown(this.toast)) this.draw(left);
    else this.chats = left;
  }

  private draw(chats: number[]): void {
    this.host.dismissToast(this.toast);
    this.chats = chats;
    const newest = chats[chats.length - 1];
    if (newest === undefined) return;
    const title = this.host.chatTitle(newest);
    this.toast = this.host.toast(chats.length === 1 ? this.kind.one(title) : this.kind.several(chats.length, title), 'info', {
      label: t('summary.ready.review'),
      run: () => this.host.review(newest),
    });
  }
}

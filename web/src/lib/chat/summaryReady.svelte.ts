// SPDX-License-Identifier: AGPL-3.0-or-later
// Tells the user once when a summary draft starts waiting for review (#820),
// whichever chat or page is on screen. One toast covers every chat: a page
// that slept gets all the drafts it missed at once (#736).

import { SvelteMap } from 'svelte/reactivity';
import type { GenerationEvent } from '../api/types';
import { t } from '../i18n/index.svelte';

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
  /** The chat's summary panel is on screen. */
  reviewing(chatId: number): boolean;
  chatTitle(chatId: number): string;
  openSummary(chatId: number): void;
}

export class SummaryReady {
  /** Chats whose job just ended, with whether it left an open draft. */
  private settling = new SvelteMap<number, boolean>();
  /** Drafts that became ready while the page was hidden. */
  private held = new Set<number>();
  private toast = 0;
  /** The chats the toast stands for, newest last. */
  private chats = $state.raw<number[]>([]);

  constructor(private readonly host: ReadyHost) {
    if (typeof document !== 'undefined') document.addEventListener('visibilitychange', () => this.release());
  }

  apply({ op, generation: g }: GenerationEvent): void {
    const chatId = g.chat_id;
    if (g.kind !== 'summary' || chatId === null) return;
    if (op === 'finished' || op === 'interrupted') {
      if (!this.settling.has(chatId)) setTimeout(() => this.settled(chatId), SETTLE_MS);
      this.settling.set(chatId, g.draft === 'open');
    } else if (op === 'draft') {
      // Outside the settling time an open draft is one edited in some tab.
      if (this.settling.has(chatId)) this.settling.set(chatId, g.draft === 'open');
      if (g.draft !== 'open') this.reviewed(chatId);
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
    this.toast = this.host.toast(chats.length === 1 ? t('summary.ready.one', { title }) : t('summary.ready.several', { count: chats.length, title }), 'info', {
      label: t('summary.ready.review'),
      run: () => this.host.openSummary(newest),
    });
  }
}

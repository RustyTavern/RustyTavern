// SPDX-License-Identifier: AGPL-3.0-or-later
// Chat search (CHAT-12): what the search page is limited to, and requests to
// show one message in its chat once that chat is on screen.

import { app } from '../app.svelte';

export type Scope = { kind: 'chat'; id: number; title: string } | { kind: 'character'; id: number; name: string } | null;

class SearchState {
  scope = $state<Scope>(null);
  /** Bumped when the scope is set from elsewhere, so the page focuses its box. */
  asked = $state(0);
  /** chat id -> the message to scroll to the next time that chat shows. */
  jumps = $state<Record<number, number>>({});

  /** Opens the search page, limited to a chat or a character's chats, or everything. */
  open(scope: Scope = null): void {
    this.scope = scope;
    this.asked++;
    app.open({ kind: 'search' });
  }

  /** Opens the chat and asks it to show the message. */
  jump(chatId: number, messageId: number): void {
    this.jumps = { ...this.jumps, [chatId]: messageId };
    app.open({ kind: 'chat', id: chatId });
  }

  take(chatId: number): number | undefined {
    const id = this.jumps[chatId];
    if (id === undefined) return undefined;
    const next = { ...this.jumps };
    delete next[chatId];
    this.jumps = next;
    return id;
  }
}

export const search = new SearchState();

// SPDX-License-Identifier: AGPL-3.0-or-later
// Which connection and preset each open chat replies with (GEN-07). The chat
// bar and the reply error both read it, so they agree on the default to
// offer when a locked connection fails.

import { http } from '../api/http';
import type { ChatConnection } from '../api/types';

class ConnectionInfo {
  private byChat = $state<Record<number, ChatConnection>>({});

  get(chatId: number): ChatConnection | null {
    return this.byChat[chatId] ?? null;
  }

  async load(chatId: number): Promise<ChatConnection | null> {
    try {
      const v = await http.get<ChatConnection>(`/api/chats/${chatId}/connection`);
      this.byChat[chatId] = v;
      return v;
    } catch {
      // The chat bar keeps the last known value.
      return this.get(chatId);
    }
  }

  /** The default to offer instead of this chat's locked connection. */
  fallbackFor(chatId: number): { id: number; name: string } | null {
    const c = this.get(chatId)?.connection;
    if (!c || c.from === 'user' || c.from === 'fallback') return null;
    return c.default ?? null;
  }
}

export const connectionInfo = new ConnectionInfo();

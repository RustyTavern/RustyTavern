// SPDX-License-Identifier: AGPL-3.0-or-later
// Messages written while the server could not be reached (SYS-07): the list of
// them across chats, and the reply asked for once they are delivered. Several
// that waited together get one reply, after the last, as if typed in one go.

import type { Changed } from '../api/types';
import { registry } from '../ext/registry.svelte';
import { messageChat, outbox, type Settled, type UnsentMessage } from '../sync/outbox';
import { knownChat } from './chat.svelte';
import { clearDraft, loadDraft } from './drafts';
import { queue } from './generation.svelte';

export class Unsent {
  messages = $state.raw<UnsentMessage[]>([]);
  /** Chats with a delivered message that still wants its reply. */
  private owed = new Set<number>();
  private started = false;

  start(onerror: (e: unknown) => void): void {
    if (this.started) return;
    this.started = true;
    const refresh = () => {
      this.messages = outbox.messages();
      this.askOwed(onerror);
    };
    outbox.onSettled((s) => {
      this.settled(s);
      this.askOwed(onerror);
    });
    outbox.onChange(refresh);
    refresh();
  }

  private settled(s: Settled): void {
    const id = messageChat(s.op);
    if (id === null || s.disposition.kind !== 'done') return;
    knownChat(id)?.delivered(s.result as Changed);
    // Another tab with the same queue may have delivered it; that one asks.
    if (!s.mine) return;
    // Before the reply is asked for: what extensions add to its prompt depends
    // on this message, and its event may still be on its way (#774).
    if (s.op.body.send_as === undefined) registry.sent?.((s.result as Changed).message);
    if (s.op.reply) this.owed.add(id);
  }

  /** Asks in every chat where nothing typed earlier is still on its way. */
  private askOwed(onerror: (e: unknown) => void): void {
    for (const id of [...this.owed]) {
      if (outbox.queue.items.some((p) => p.lane === `chat:${id}`)) continue;
      this.owed.delete(id);
      const chat = knownChat(id);
      const asked = chat?.askReply ? chat.askReply() : this.askUnseen(id).catch(onerror);
      if (chat) chat.replyAsked = asked;
    }
  }

  /** No view shows the chat: ask with the instruction its bar was left with. */
  private async askUnseen(id: number): Promise<void> {
    const key = `guide:${id}`;
    const instruction = (await loadDraft(key)).trim();
    await queue.generate(id, 'new', undefined, undefined, undefined, instruction || undefined);
    if (instruction) clearDraft(key);
  }
}

export const unsent = new Unsent();

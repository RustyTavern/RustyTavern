// SPDX-License-Identifier: AGPL-3.0-or-later
import 'fake-indexeddb/auto';
import { describe, expect, it } from 'vitest';
import type { ChatEventPayload, Message } from '../api/types.gen';
import { ChatState } from './chat.svelte';

function stored(id: number, text: string, kind: Message['author_kind'] = 'user'): Message {
  return {
    id, chat_id: 1, parent_id: null, author_kind: kind, author_id: null, author_name: 'You', hidden: false,
    status: 'complete', active_swipe: 0, swipe_count: 1, parts: [{ kind: 'text', content: text }], rev: 1, created_at: 0,
  } as Message;
}

const added = (m: Message): ChatEventPayload => ({ chat_id: 1, head: m.id, op: 'message_added', message: m });

describe('pending sent messages', () => {
  it('give way when the stored copy arrives by the stream, before the POST answers', () => {
    const c = new ChatState(1);
    c.pending.push({ op_id: 'a', text: 'Knock.' });
    c.applyEvent(added(stored(10, 'Knock.')), 1);
    expect(c.pending).toHaveLength(0);
    expect(c.messages.map((m) => m.id)).toEqual([10]);
  });

  it('settles one pending per stored message when texts repeat', () => {
    const c = new ChatState(1);
    c.pending.push({ op_id: 'a', text: 'Hi' }, { op_id: 'b', text: 'Hi' });
    c.applyEvent(added(stored(10, 'Hi')), 1);
    expect(c.pending.map((p) => p.op_id)).toEqual(['b']);
  });

  it('ignores replies and failed sends', () => {
    const c = new ChatState(1);
    c.pending.push({ op_id: 'a', text: 'Hi', failed: 'Not sent.' });
    c.applyEvent(added(stored(10, 'Hi', 'character')), 1);
    c.applyEvent(added(stored(11, 'Hi')), 2);
    expect(c.pending).toHaveLength(1);
  });

  it('give way when a reload returns the stored copy and the stream event is then stale (#555)', () => {
    const c = new ChatState(1);
    c.pending.push({ op_id: 'a', text: 'Knock.' });
    const view = { title: 't', rev: 5, head_message_id: 10, members: [], kind: 'solo', has_more: false, messages: [stored(10, 'Knock.')] };
    (c as unknown as { applyView: (v: unknown, m: string) => void }).applyView(view, 'replace');
    expect(c.pending).toHaveLength(0);
    c.applyEvent(added(stored(10, 'Knock.')), 5);
    expect(c.messages.map((m) => m.id)).toEqual([10]);
    expect(c.pending).toHaveLength(0);
  });
});

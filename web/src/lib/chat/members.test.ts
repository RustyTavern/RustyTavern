// SPDX-License-Identifier: AGPL-3.0-or-later
import 'fake-indexeddb/auto';
import { describe, expect, it } from 'vitest';
import type { ChatEventPayload, Member } from '../api/types.gen';
import { ChatState } from './chat.svelte';

const changed = (history: Member['history']): ChatEventPayload => ({
  chat_id: 1, head: null, op: 'members_changed', members: [{ character_id: 3, history } as Member],
});

describe('member changes', () => {
  it('apply when the POST answer set the revision before the event arrived', () => {
    const c = new ChatState(1);
    c.rev = 5;
    c.applyEvent(changed('present'), 5);
    expect(c.members.map((m) => m.history)).toEqual(['present']);
  });

  it('are ignored when older than what the chat already has', () => {
    const c = new ChatState(1);
    c.rev = 5;
    c.applyEvent(changed('present'), 4);
    expect(c.members).toEqual([]);
  });
});

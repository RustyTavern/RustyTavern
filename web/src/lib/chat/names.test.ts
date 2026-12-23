// SPDX-License-Identifier: AGPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type { Message } from '../api/types';
import { ChatState } from './chat.svelte';
import { fillNames } from './names';

describe('fillNames', () => {
  it('fills the names in any spelling', () => {
    expect(fillNames('{{Char}} sees {{ user }}, <BOT> and <User>.', 'Sera', 'Rin')).toBe('Sera sees Rin, Sera and Rin.');
  });

  it('leaves other text and names with special characters alone', () => {
    expect(fillNames('<b>{{time}} {{users}} {{user', 'A', 'B')).toBe('<b>{{time}} {{users}} {{user');
    expect(fillNames('{{user}}', 'A', '$& {{char}}')).toBe('$& {{char}}');
  });
});

describe('ChatState.shownText', () => {
  const say = (author_kind: string, author_name: string) =>
    ({ author_kind, author_name, parts: [{ kind: 'text', content: '{{char}} and {{user}}' }] }) as unknown as Message;

  it('names the character who wrote it, else the first member still there', () => {
    const chat = new ChatState(1);
    const member = (name: string, position: number, left: number | null) => ({ name, position, left_at_message_id: left });
    chat.members = [member('Bo', 2, null), member('Gone', 0, 5), member('Ann', 1, null)] as unknown as typeof chat.members;
    chat.userName = 'Rin';
    expect(chat.shownText(say('character', 'Bo'))).toBe('Bo and Rin');
    expect(chat.shownText(say('narrator', 'Narrator'))).toBe('Ann and Rin');
  });
});

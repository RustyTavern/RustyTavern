// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { CHAT_CONNECTION, inUse } from './summarySettings';

const entries = (o: Record<string, unknown>) => Object.fromEntries(Object.entries(o).map(([k, value]) => [k, { value, rev: 1 }]));

describe('the summary settings in use', () => {
  it('are the built-in ones when nothing is set', () => {
    expect(inUse({}, {})).toEqual({
      summary_hide: true,
      summary_keep_recent: 0,
      summary_position: 'before_history',
      summary_depth: 4,
      summary_template: '',
      summary_prompt: '',
      summary_max_tokens: 600,
      summary_connection: null,
      summary_auto_every: 0,
      summary_auto_idle: 0,
      summary_auto_when_off: false,
      summary_auto_save: false,
    });
  });

  it('come from all chats until the chat has its own', () => {
    const all = entries({ summary_prompt: 'Short.', summary_auto_every: 30, summary_connection: 5 });
    expect(inUse({}, all)).toMatchObject({ summary_prompt: 'Short.', summary_auto_every: 30, summary_connection: 5 });
    expect(inUse(entries({ summary_prompt: 'Long.' }), all)).toMatchObject({ summary_prompt: 'Long.', summary_auto_every: 30 });
  });

  it('a chat can turn off what all chats have on', () => {
    const all = entries({ summary_hide: false, summary_auto_every: 30, summary_auto_save: true, summary_prompt: 'Short.', summary_connection: 5 });
    const own = entries({ summary_hide: true, summary_auto_every: 0, summary_auto_save: false, summary_prompt: '', summary_connection: CHAT_CONNECTION });
    expect(inUse(own, all)).toEqual(inUse({}, {}));
  });

  it('a value of the wrong type is the built-in one', () => {
    expect(inUse(entries({ summary_auto_every: 'often', summary_max_tokens: 0, summary_depth: -1 }), {})).toEqual(inUse({}, {}));
  });
});

// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { CHAT_CONNECTION } from '../chat/summarySettings';
import { BUILT_IN, CHAT_KEYS, CHAT_TRACKER_KEYS, isChanged, longChats, rowShown, ROWS, SECTIONS, toStore, typedCount, type CountKey } from './longChats';

const entries = (o: Record<string, unknown>) => Object.fromEntries(Object.entries(o).map(([k, value]) => [k, { value, rev: 1 }]));
const keys = SECTIONS.flatMap((s) => [...s.shown, ...(s.more?.keys ?? [])]);

describe('the settings for long chats', () => {
  it('are each on the page once', () => {
    expect([...keys].sort()).toEqual(Object.keys(ROWS).sort());
    expect(Object.keys(BUILT_IN).sort()).toEqual(Object.keys(ROWS).sort());
  });

  it('are the built-in ones of the server when nothing is set', () => {
    expect(BUILT_IN).toMatchObject({
      history_keep_newest: 1,
      recall_earlier: false, recall_level: 'balanced', recall_messages: 4, recall_share: 10,
      memory_hide: true, memory_connection: null, memory_max_tokens: 600, memory_prompt: '', memory_combine_prompt: '',
      tracker_every: 1, tracker_connection: null, tracker_max_tokens: 800, tracker_in_prompt: true, tracker_depth: 1,
    });
  });

  it('a value of the wrong type is the built-in one, and no change', () => {
    const wrong = entries({ memory_hide: 'no', memory_max_tokens: 0, tracker_every: 'often', tracker_depth: -1, history_keep_newest: 0, memory_connection: 'x', recall_earlier: 1, recall_level: 'loud', recall_messages: 0, recall_share: '5' });
    expect(longChats({}, wrong)).toEqual(BUILT_IN);
    expect(keys.filter((k) => isChanged(k, wrong))).toEqual([]);
  });

  it('are changed when another value is stored', () => {
    const all = entries({ memory_hide: true, tracker_every: 0, memory_prompt: 'Short.', tracker_connection: 7 });
    expect(keys.filter((k) => isChanged(k, all))).toEqual(['memory_prompt', 'tracker_every', 'tracker_connection']);
  });

  it('a chat has its own summary, recall and tracker settings and none for memories', () => {
    expect(CHAT_KEYS.every((k) => /^(summary|recall)_/.test(k) || k === 'history_keep_newest')).toBe(true);
    expect(CHAT_KEYS).toHaveLength(17);
    expect(CHAT_TRACKER_KEYS).toEqual(['tracker_every', 'tracker_connection', 'tracker_max_tokens', 'tracker_in_prompt', 'tracker_depth']);
  });

  it('the depth shows only for a summary inside the history', () => {
    expect(rowShown('summary_depth', BUILT_IN)).toBe(false);
    expect(rowShown('summary_depth', { ...BUILT_IN, summary_position: 'depth' })).toBe(true);
    expect(rowShown('tracker_depth', BUILT_IN)).toBe(true);
  });
});

describe('what a box with a number stands for', () => {
  const cases: [CountKey, string, number][] = [
    ['tracker_every', '', 0],
    ['summary_auto_idle', '0', 0],
    ['summary_auto_every', '12.7', 12],
    ['history_keep_newest', '', 1],
    ['history_keep_newest', '0', 1],
    ['history_keep_newest', '-4', 1],
    ['recall_messages', '', 4],
    ['recall_share', '80', 50],
    ['memory_max_tokens', '', 600],
    ['tracker_max_tokens', '', 800],
    ['tracker_depth', '', 1],
    ['tracker_depth', '0', 0],
    ['tracker_depth', '99999', 1000],
  ];
  it.each(cases)('%s with "%s" is %i', (key, typed, n) => {
    expect(typedCount(key, typed)).toBe(n);
  });
});

describe('what is stored', () => {
  it('for all chats, nothing for the built-in value', () => {
    for (const k of keys) expect(toStore(k, BUILT_IN[k], false), k).toBe(null);
    expect(toStore('summary_connection', 5, false)).toBe(5);
    expect(toStore('memory_hide', false, false)).toBe(false);
    expect(toStore('tracker_every', 0, false)).toBe(0);
  });

  it('for a chat, always what was picked', () => {
    expect(toStore('summary_hide', true, true)).toBe(true);
    expect(toStore('summary_auto_every', 0, true)).toBe(0);
    expect(toStore('summary_prompt', '', true)).toBe('');
    expect(toStore('summary_connection', null, true)).toBe(CHAT_CONNECTION);
    expect(toStore('tracker_connection', null, true)).toBe(CHAT_CONNECTION);
    expect(longChats(entries({ tracker_connection: CHAT_CONNECTION }), entries({ tracker_connection: 7 })).tracker_connection).toBeNull();
  });
});

// SPDX-License-Identifier: AGPL-3.0-or-later
// The summary settings in use in a chat (#875): the chat's own value, else
// the one for all chats, else the built-in one. The server resolves them the
// same way (rt-engine summary and prompt::summary); a value of the wrong
// type counts as the built-in one there too, whichever level it is on.

import type { Entry } from '../api/types';

type Entries = Record<string, Entry>;

/** What the server uses when none is set (rt-engine summary::DEFAULT_MAX_TOKENS). */
export const DEFAULT_MAX_TOKENS = 600;

/**
 * The value of `summary_connection` that means the connection the chat
 * replies with, for a chat that leaves the one set for all chats. Only a
 * number names a connection.
 */
export const CHAT_CONNECTION = 'chat';

export interface SummarySettings {
  summary_hide: boolean;
  summary_keep_recent: number;
  summary_position: 'before_history' | 'depth';
  summary_depth: number;
  /** Blank is the built-in wrapping. */
  summary_template: string;
  /** Blank is the built-in prompt. */
  summary_prompt: string;
  summary_max_tokens: number;
  /** A connection's id, or null for the one the chat replies with. */
  summary_connection: number | null;
  summary_auto_every: number;
  summary_auto_idle: number;
  summary_auto_when_off: boolean;
  summary_auto_save: boolean;
}

export type SummaryKey = keyof SummarySettings;

export function inUse(own: Entries, all: Entries): SummarySettings {
  const value = (key: SummaryKey): unknown => (own[key] ?? all[key])?.value;
  const count = (key: SummaryKey, fallback: number): number => {
    const v = value(key);
    return typeof v === 'number' && v >= 0 ? Math.floor(v) : fallback;
  };
  const text = (key: SummaryKey): string => {
    const v = value(key);
    return typeof v === 'string' ? v : '';
  };
  const connection = value('summary_connection');
  return {
    summary_hide: value('summary_hide') !== false,
    summary_keep_recent: count('summary_keep_recent', 0),
    summary_position: value('summary_position') === 'depth' ? 'depth' : 'before_history',
    summary_depth: count('summary_depth', 4),
    summary_template: text('summary_template'),
    summary_prompt: text('summary_prompt'),
    summary_max_tokens: count('summary_max_tokens', 0) || DEFAULT_MAX_TOKENS,
    summary_connection: typeof connection === 'number' ? connection : null,
    summary_auto_every: count('summary_auto_every', 0),
    summary_auto_idle: count('summary_auto_idle', 0),
    summary_auto_when_off: value('summary_auto_when_off') === true,
    summary_auto_save: value('summary_auto_save') === true,
  };
}

const BUILT_IN = inUse({}, {});

/**
 * What to store when the user picks `value`. For all chats the built-in
 * value is no entry at all. A chat stores what was picked even when it is
 * the same as for all chats, so it stays when that one changes.
 */
export function toStore<K extends SummaryKey>(key: K, value: SummarySettings[K], forChat: boolean): unknown {
  if (!forChat) return value === BUILT_IN[key] ? null : value;
  return key === 'summary_connection' && value === null ? CHAT_CONNECTION : value;
}

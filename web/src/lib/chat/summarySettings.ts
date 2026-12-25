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

/** Reads settings by key: the chat's own value, else the one for all chats, else the fallback. */
export function reader(own: Entries, all: Entries) {
  const value = (key: string): unknown => (own[key] ?? all[key])?.value;
  return {
    value,
    flag: (key: string, fallback: boolean): boolean => {
      const v = value(key);
      return typeof v === 'boolean' ? v : fallback;
    },
    count: (key: string, fallback: number): number => {
      const v = value(key);
      return typeof v === 'number' && v >= 0 ? Math.floor(v) : fallback;
    },
    text: (key: string): string => {
      const v = value(key);
      return typeof v === 'string' ? v : '';
    },
    connection: (key: string): number | null => {
      const v = value(key);
      return typeof v === 'number' ? v : null;
    },
  };
}

export function inUse(own: Entries, all: Entries): SummarySettings {
  const { value, flag, count, text, connection } = reader(own, all);
  return {
    summary_hide: flag('summary_hide', true),
    summary_keep_recent: count('summary_keep_recent', 0),
    summary_position: value('summary_position') === 'depth' ? 'depth' : 'before_history',
    summary_depth: count('summary_depth', 4),
    summary_template: text('summary_template'),
    summary_prompt: text('summary_prompt'),
    summary_max_tokens: count('summary_max_tokens', 0) || DEFAULT_MAX_TOKENS,
    summary_connection: connection('summary_connection'),
    summary_auto_every: count('summary_auto_every', 0),
    summary_auto_idle: count('summary_auto_idle', 0),
    summary_auto_when_off: flag('summary_auto_when_off', false),
    summary_auto_save: flag('summary_auto_save', false),
  };
}

/**
 * The setting `history_keep_newest`: how many of the newest messages the
 * model gets even when a summary or memory covers them. At least one, as on
 * the server (rt-engine prompt::keep_newest).
 */
export function keepNewest(value: unknown): number {
  return typeof value === 'number' && value >= 1 ? Math.floor(value) : 1;
}

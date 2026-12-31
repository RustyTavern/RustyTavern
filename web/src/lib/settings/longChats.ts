// SPDX-License-Identifier: AGPL-3.0-or-later
// The settings that keep a long chat on track: the summary, memories and
// trackers. The Long chats page, a chat's Summary panel and the find box all
// read their rows from here. Pure apart from the texts, so it is unit tested.

import type { Entry } from '../api/types';
import { CHAT_CONNECTION, inUse, keepNewest, reader, DEFAULT_MAX_TOKENS as SUMMARY_TOKENS, type SummarySettings } from '../chat/summarySettings';
import { t } from '../i18n/index.svelte';

type Entries = Record<string, Entry>;

/** rt-engine prompt::recall, DEFAULT_MESSAGES and DEFAULT_SHARE. */
const RECALL_MESSAGES = 4;
const RECALL_SHARE = 10;
/** The names of rt_prompt::recall::Level, the default second. */
export const RECALL_LEVELS = ['quiet', 'balanced', 'eager'] as const;
export type RecallLevel = (typeof RECALL_LEVELS)[number];
/** What the server uses when none is set (rt-engine scene::DEFAULT_MAX_TOKENS). */
const MEMORY_TOKENS = 600;
/** rt-engine trackers::DEFAULT_MAX_TOKENS. */
const TRACKER_TOKENS = 800;

export interface LongChats extends SummarySettings {
  history_keep_newest: number;
  recall_earlier: boolean;
  recall_level: RecallLevel;
  recall_messages: number;
  /** Of the context size, in percent. */
  recall_share: number;
  memory_hide: boolean;
  /** A connection's id, or null for the one the chat replies with. */
  memory_connection: number | null;
  memory_max_tokens: number;
  /** Blank is the built-in prompt. */
  memory_prompt: string;
  memory_combine_prompt: string;
  tracker_every: number;
  tracker_connection: number | null;
  tracker_max_tokens: number;
  tracker_in_prompt: boolean;
  tracker_depth: number;
}

export type LongChatKey = keyof LongChats;

/** The settings that are a number. */
export type CountKey = { [K in LongChatKey]: number extends LongChats[K] ? (null extends LongChats[K] ? never : K) : never }[LongChatKey];

export type Control =
  | { kind: 'switch' | 'connection' | 'place' | 'level' | 'line' | 'text' }
  | {
      kind: 'count';
      min: number;
      max: number;
      unit?: () => string;
      /** 0 turns it off, and an empty box is 0. Elsewhere an empty box is the built-in number. */
      off?: true;
    };

export interface Row {
  name: () => string;
  help?: () => string;
  control: Control;
}

const messages = () => t('settings.row.unit.messages');
const minutes = () => t('settings.row.unit.minutes');
const tokens = () => t('settings.row.unit.tokens');
const percent = () => t('settings.row.unit.percentOfContext');

export const ROWS: Record<LongChatKey, Row> = {
  history_keep_newest: { name: () => t('summary.keepNewest'), help: () => t('summary.keepNewestHint'), control: { kind: 'count', min: 1, max: 10_000, unit: messages } },

  recall_earlier: { name: () => t('settings.longChats.recall.on'), help: () => t('settings.longChats.recall.onHint'), control: { kind: 'switch' } },
  recall_level: { name: () => t('settings.longChats.recall.level'), help: () => t('settings.longChats.recall.levelHint'), control: { kind: 'level' } },
  recall_messages: { name: () => t('settings.longChats.recall.messages'), help: () => t('settings.longChats.recall.messagesHint'), control: { kind: 'count', min: 1, max: 100, unit: messages } },
  recall_share: { name: () => t('settings.longChats.recall.share'), help: () => t('settings.longChats.recall.shareHint'), control: { kind: 'count', min: 1, max: 50, unit: percent } },

  summary_auto_every: { name: () => t('summary.autoEvery'), help: () => t('summary.autoEveryHint'), control: { kind: 'count', min: 0, max: 10_000, unit: messages, off: true } },
  summary_auto_save: { name: () => t('summary.autoSave'), help: () => t('summary.autoSaveHint'), control: { kind: 'switch' } },
  summary_hide: { name: () => t('summary.hide'), help: () => t('summary.hideHint'), control: { kind: 'switch' } },
  summary_auto_idle: { name: () => t('summary.autoIdle'), help: () => t('summary.autoIdleHint'), control: { kind: 'count', min: 0, max: 100_000, unit: minutes, off: true } },
  summary_auto_when_off: { name: () => t('summary.autoWhenOff'), help: () => t('summary.autoWhenOffHint'), control: { kind: 'switch' } },
  summary_keep_recent: { name: () => t('summary.keepRecent'), help: () => t('summary.keepRecentHint'), control: { kind: 'count', min: 0, max: 10_000, unit: messages } },
  summary_connection: { name: () => t('summary.connection'), control: { kind: 'connection' } },
  summary_max_tokens: { name: () => t('summary.maxTokens'), help: () => t('summary.maxTokensHint', { count: SUMMARY_TOKENS }), control: { kind: 'count', min: 1, max: 100_000, unit: tokens } },
  summary_position: { name: () => t('summary.position'), control: { kind: 'place' } },
  summary_depth: { name: () => t('summary.depth'), control: { kind: 'count', min: 0, max: 1000 } },
  summary_prompt: { name: () => t('summary.prompt'), help: () => t('summary.promptHint'), control: { kind: 'text' } },
  summary_template: { name: () => t('summary.template'), help: () => t('summary.templateHint', { marker: '{{summary}}' }), control: { kind: 'line' } },

  memory_hide: { name: () => t('memory.settings.hide'), help: () => t('memory.settings.hideHint'), control: { kind: 'switch' } },
  memory_connection: { name: () => t('memory.settings.connection'), control: { kind: 'connection' } },
  memory_max_tokens: { name: () => t('memory.settings.maxTokens'), help: () => t('memory.settings.maxTokensHint', { count: MEMORY_TOKENS }), control: { kind: 'count', min: 1, max: 100_000, unit: tokens } },
  memory_prompt: { name: () => t('memory.settings.prompt'), help: () => t('memory.settings.promptHint'), control: { kind: 'text' } },
  memory_combine_prompt: { name: () => t('memory.settings.combinePrompt'), help: () => t('memory.settings.combinePromptHint'), control: { kind: 'text' } },

  tracker_every: { name: () => t('settings.longChats.tracker.every'), help: () => t('settings.longChats.tracker.everyHint'), control: { kind: 'count', min: 0, max: 10_000, unit: messages, off: true } },
  tracker_connection: { name: () => t('settings.longChats.tracker.connection'), control: { kind: 'connection' } },
  tracker_max_tokens: { name: () => t('settings.longChats.tracker.maxTokens'), help: () => t('settings.longChats.tracker.maxTokensHint', { count: TRACKER_TOKENS }), control: { kind: 'count', min: 1, max: 100_000, unit: tokens } },
  tracker_in_prompt: { name: () => t('settings.longChats.tracker.inPrompt'), help: () => t('settings.longChats.tracker.inPromptHint'), control: { kind: 'switch' } },
  tracker_depth: { name: () => t('settings.longChats.tracker.depth'), help: () => t('settings.longChats.tracker.depthHint'), control: { kind: 'count', min: 0, max: 1000, unit: messages } },
};

export interface Section {
  id: 'prompt' | 'recall' | 'summaries' | 'memories' | 'trackers';
  title: () => string;
  shown: LongChatKey[];
  /** The settings in the section's fold, and the fold's name. */
  more?: { title: () => string; keys: LongChatKey[] };
}

export const SECTIONS: Section[] = [
  { id: 'prompt', title: () => t('settings.longChats.prompt'), shown: ['history_keep_newest'] },
  {
    id: 'recall',
    title: () => t('settings.longChats.recall.title'),
    shown: ['recall_earlier', 'recall_level'],
    more: { title: () => t('settings.longChats.recall.more'), keys: ['recall_messages', 'recall_share'] },
  },
  {
    id: 'summaries',
    title: () => t('settings.longChats.summaries'),
    shown: ['summary_auto_every', 'summary_auto_save', 'summary_hide'],
    more: {
      title: () => t('settings.longChats.moreSummaries'),
      keys: [
        'summary_auto_idle', 'summary_auto_when_off', 'summary_keep_recent', 'summary_connection', 'summary_max_tokens',
        'summary_position', 'summary_depth', 'summary_prompt', 'summary_template',
      ],
    },
  },
  {
    id: 'memories',
    title: () => t('settings.longChats.memories'),
    shown: ['memory_hide'],
    more: { title: () => t('settings.longChats.moreMemories'), keys: ['memory_connection', 'memory_max_tokens', 'memory_prompt', 'memory_combine_prompt'] },
  },
  {
    id: 'trackers',
    title: () => t('settings.longChats.trackers'),
    shown: ['tracker_every'],
    more: { title: () => t('settings.longChats.moreTrackers'), keys: ['tracker_connection', 'tracker_max_tokens', 'tracker_in_prompt', 'tracker_depth'] },
  },
];

/** The settings a chat can have for itself, in the order its Summary panel shows them. */
export const CHAT_KEYS: LongChatKey[] = SECTIONS.filter((s) => s.id !== 'memories' && s.id !== 'trackers').flatMap((s) => [...s.shown, ...(s.more?.keys ?? [])]);

/** The same for its Trackers panel. */
export const CHAT_TRACKER_KEYS: LongChatKey[] = SECTIONS.filter((s) => s.id === 'trackers').flatMap((s) => [...s.shown, ...(s.more?.keys ?? [])]);

/** Whether a row has something to set: the depth counts only for a summary inside the history. */
export function rowShown(key: LongChatKey, now: LongChats): boolean {
  return key !== 'summary_depth' || now.summary_position === 'depth';
}

export function recallLevel(value: unknown): RecallLevel {
  return RECALL_LEVELS.find((l) => l === value) ?? 'balanced';
}

const LEVEL_NAMES: Record<RecallLevel, () => string> = {
  quiet: () => t('settings.longChats.recall.levels.quiet'),
  balanced: () => t('settings.longChats.recall.levels.balanced'),
  eager: () => t('settings.longChats.recall.levels.eager'),
};

export const levelName = (level: RecallLevel) => LEVEL_NAMES[level]();

/** The values in use for a chat with settings `own`, or for all chats without. */
export function longChats(own: Entries, all: Entries): LongChats {
  const { flag, count, text, connection } = reader(own, all);
  return {
    ...inUse(own, all),
    history_keep_newest: keepNewest((own['history_keep_newest'] ?? all['history_keep_newest'])?.value),
    recall_earlier: flag('recall_earlier', false),
    recall_level: recallLevel((own['recall_level'] ?? all['recall_level'])?.value),
    recall_messages: count('recall_messages', 0) || RECALL_MESSAGES,
    recall_share: count('recall_share', 0) || RECALL_SHARE,
    memory_hide: flag('memory_hide', true),
    memory_connection: connection('memory_connection'),
    memory_max_tokens: count('memory_max_tokens', 0) || MEMORY_TOKENS,
    memory_prompt: text('memory_prompt'),
    memory_combine_prompt: text('memory_combine_prompt'),
    tracker_every: count('tracker_every', 1),
    tracker_connection: connection('tracker_connection'),
    tracker_max_tokens: count('tracker_max_tokens', 0) || TRACKER_TOKENS,
    tracker_in_prompt: flag('tracker_in_prompt', true),
    tracker_depth: count('tracker_depth', 1),
  };
}

export const BUILT_IN = longChats({}, {});

/** Whether all chats have another value than the built-in one. */
export function isChanged(key: LongChatKey, all: Entries): boolean {
  return key in all && longChats({}, all)[key] !== BUILT_IN[key];
}

/**
 * What to store when the user picks `value`. For all chats the built-in
 * value is no entry at all. A chat stores what was picked even when it is
 * the same as for all chats, so it stays when that one changes.
 */
export function toStore<K extends LongChatKey>(key: K, value: LongChats[K], forChat: boolean): unknown {
  if (!forChat) return value === BUILT_IN[key] ? null : value;
  return ROWS[key].control.kind === 'connection' && value === null ? CHAT_CONNECTION : value;
}

/** The number a box with `typed` in it stands for. */
export function typedCount(key: CountKey, typed: string): number {
  const c = ROWS[key].control as Extract<Control, { kind: 'count' }>;
  const n = Math.floor(Number(typed));
  if (!typed.trim() || !Number.isFinite(n)) return c.off ? 0 : BUILT_IN[key];
  return Math.min(c.max, Math.max(c.min, n));
}

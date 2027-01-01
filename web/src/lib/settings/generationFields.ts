// SPDX-License-Identifier: AGPL-3.0-or-later
// The fields on Settings, Reply settings, in one place so the page, the find
// box and the tests agree on what exists. Pure apart from the texts.

import type { Entry } from '../api/types';
import type { PlainKey } from '../i18n/index.svelte';

/** Built-in values used when a field is empty. They mirror the server:
 *  `DEFAULT_MAX_TOKENS` and the `lore_scan_depth` fallback in
 *  crates/rt-engine/src/prompt/options.rs, and `DEFAULT_BUDGET` in
 *  crates/rt-prompt/src/finish.rs and `DEFAULT_LIMIT` in
 *  crates/rt-core/src/grammar.rs. defaults.test.ts fails if they drift. */
export const BUILT_IN = { maxTokens: 300, scanDepth: 2, finishBudget: 40, grammarLimit: 25, toolRounds: 5 } as const;

/** Range of the finishing budget; the server clamps to the same
 *  (`MIN_BUDGET`, `MAX_BUDGET` in crates/rt-prompt/src/finish.rs). */
export const FINISH_BUDGET = { min: 10, max: 100 } as const;

/** Neutral sampler names; the server maps them for each backend. Empty means
 *  the value is not sent and the connected backend decides. */
export const SAMPLERS = [
  { key: 'temperature', label: 'settings.generation.sampler.temperature', help: 'settings.generation.help.temperature', step: 0.01 },
  { key: 'min_p', label: 'settings.generation.sampler.minP', help: 'settings.generation.help.minP', step: 0.01 },
  { key: 'top_p', label: 'settings.generation.sampler.topP', help: 'settings.generation.help.topP', step: 0.01 },
  { key: 'top_k', label: 'settings.generation.sampler.topK', help: 'settings.generation.help.topK', step: 1 },
  { key: 'typical_p', label: 'settings.generation.sampler.typicalP', help: 'settings.generation.help.typicalP', step: 0.01 },
  { key: 'tfs', label: 'settings.generation.sampler.tfs', help: 'settings.generation.help.tfs', step: 0.01 },
  { key: 'top_a', label: 'settings.generation.sampler.topA', help: 'settings.generation.help.topA', step: 0.01 },
  { key: 'rep_pen', label: 'settings.generation.sampler.repPen', help: 'settings.generation.help.repPen', step: 0.01 },
  { key: 'rep_pen_range', label: 'settings.generation.sampler.repPenRange', help: 'settings.generation.help.repPenRange', step: 1 },
  { key: 'presence_penalty', label: 'settings.generation.sampler.presencePenalty', help: 'settings.generation.help.presencePenalty', step: 0.01 },
  { key: 'frequency_penalty', label: 'settings.generation.sampler.frequencyPenalty', help: 'settings.generation.help.frequencyPenalty', step: 0.01 },
  { key: 'dry_multiplier', label: 'settings.generation.sampler.dryMultiplier', help: 'settings.generation.help.dryMultiplier', step: 0.01 },
  { key: 'dry_base', label: 'settings.generation.sampler.dryBase', help: 'settings.generation.help.dryBase', step: 0.01 },
  { key: 'dry_allowed_length', label: 'settings.generation.sampler.dryAllowedLength', help: 'settings.generation.help.dryAllowedLength', step: 1 },
  { key: 'dry_range', label: 'settings.generation.sampler.dryRange', help: 'settings.generation.help.dryRange', step: 1, min: 0, unit: 'tokens' },
  { key: 'xtc_threshold', label: 'settings.generation.sampler.xtcThreshold', help: 'settings.generation.help.xtcThreshold', step: 0.01 },
  { key: 'xtc_probability', label: 'settings.generation.sampler.xtcProbability', help: 'settings.generation.help.xtcProbability', step: 0.01 },
  { key: 'mirostat', label: 'settings.generation.sampler.mirostat', help: 'settings.generation.help.mirostat', step: 1 },
  { key: 'mirostat_tau', label: 'settings.generation.sampler.mirostatTau', help: 'settings.generation.help.mirostatTau', step: 0.01 },
  { key: 'mirostat_eta', label: 'settings.generation.sampler.mirostatEta', help: 'settings.generation.help.mirostatEta', step: 0.01 },
  { key: 'seed', label: 'settings.generation.sampler.seed', help: 'settings.generation.help.seed', step: 1 },
] as const;

const SAMPLER = 'sampler.';

export const UNITS = {
  tokens: 'settings.row.unit.tokens',
  messages: 'settings.row.unit.messages',
  percent: 'settings.row.unit.percent',
} as const;

export interface Field {
  /** The key it is saved as. */
  key: string;
  name: PlainKey;
  help: PlainKey;
  /** A line shown on the page itself, for the common ones. */
  short?: PlainKey;
  control: 'number' | 'switch' | 'text';
  unit?: keyof typeof UNITS;
  min?: number;
  max?: number;
  step?: number;
  /** What is used when nothing sets it: a number, or a text that says it. */
  builtIn?: number | PlainKey;
}

const sampler = (key: (typeof SAMPLERS)[number]['key'], short?: PlainKey): Field => {
  const s = SAMPLERS.find((x) => x.key === key)!;
  const { min, unit } = s as Pick<Field, 'min' | 'unit'>;
  return { key: SAMPLER + key, name: s.label, help: s.help, short, control: 'number', unit, min, step: s.step, builtIn: 'settings.generation.serverDefault' };
};

/** The samplers most people change. The others are in a fold. */
const COMMON = ['temperature', 'min_p', 'top_p', 'rep_pen'] as const;

export interface FieldSection {
  id: 'length' | 'style' | 'samplers' | 'limits';
  title: PlainKey;
  fold?: true;
  fields: Field[];
}

export const SECTIONS: FieldSection[] = [
  {
    id: 'length',
    title: 'settings.generation.section.length',
    fields: [
      { key: 'max_tokens', name: 'settings.generation.replyLength', help: 'settings.generation.help.replyLength', short: 'settings.generation.short.replyLength', control: 'number', unit: 'tokens', min: 1, max: 16_384, step: 1, builtIn: BUILT_IN.maxTokens },
      { key: 'context_length', name: 'settings.generation.contextSize', help: 'settings.generation.help.contextSize', short: 'settings.generation.short.contextSize', control: 'number', unit: 'tokens', min: 256, max: 1_048_576, step: 1, builtIn: 'settings.generation.serverDefault' },
      { key: 'finish_sentences', name: 'settings.generation.finishSentences', help: 'settings.generation.help.finishSentences', short: 'settings.generation.short.finishSentences', control: 'switch' },
    ],
  },
  {
    id: 'style',
    title: 'settings.generation.section.style',
    fields: [
      sampler('temperature', 'settings.generation.short.temperature'),
      sampler('min_p', 'settings.generation.short.minP'),
      sampler('top_p', 'settings.generation.short.topP'),
      sampler('rep_pen', 'settings.generation.short.repPen'),
    ],
  },
  {
    id: 'samplers',
    title: 'settings.generation.section.samplers',
    fold: true,
    fields: SAMPLERS.filter((s) => !(COMMON as readonly string[]).includes(s.key)).map((s) => sampler(s.key)),
  },
  {
    id: 'limits',
    title: 'settings.generation.section.limits',
    fold: true,
    fields: [
      { key: 'lore_scan_depth', name: 'settings.generation.scanDepth', help: 'settings.generation.help.scanDepth', control: 'number', unit: 'messages', min: 0, max: 1000, step: 1, builtIn: BUILT_IN.scanDepth },
      { key: 'lore_budget', name: 'settings.generation.budget', help: 'settings.generation.help.budget', control: 'number', unit: 'tokens', min: 0, step: 1, builtIn: 'settings.generation.quarterContext' },
      { key: 'finish_sentences_tokens', name: 'settings.generation.finishBudget', help: 'settings.generation.help.finishBudget', control: 'number', unit: 'tokens', ...FINISH_BUDGET, step: 1, builtIn: BUILT_IN.finishBudget },
      { key: 'grammar_limit', name: 'settings.generation.grammarLimit', help: 'settings.generation.help.grammarLimit', control: 'number', unit: 'percent', min: 0, max: 100, step: 1, builtIn: BUILT_IN.grammarLimit },
    ],
  },
];

export const FIELDS: Field[] = SECTIONS.flatMap((s) => s.fields);

/** On the Prompt page. */
export const SYSTEM_PROMPT: Field = {
  key: 'system_prompt',
  name: 'settings.generation.systemPromptTitle',
  help: 'settings.generation.help.systemPrompt',
  control: 'text',
  builtIn: 'settings.generation.systemPromptPlaceholder',
};

/** On Tools and skills for all chats, and on the page of a profile. The range
 *  is that of `rt-engine/src/tools.rs`. */
export const TOOL_ROUNDS_FIELD: Field = {
  key: 'tool_rounds',
  name: 'settings.tools.rounds',
  help: 'settings.tools.roundsAbout',
  control: 'number',
  min: 1,
  max: 20,
  step: 1,
  builtIn: BUILT_IN.toolRounds,
};

type Entries = Record<string, Entry>;

/** Older settings keep all samplers in one `samplers` object. New saves use
 *  one key each, so two tabs never collide. */
function together(entries: Entries): Record<string, unknown> {
  const v = entries['samplers']?.value;
  return v && typeof v === 'object' ? (v as Record<string, unknown>) : {};
}

/** What a place itself sets, or null. */
export function valueSet(entries: Entries, key: string): unknown {
  const own = entries[key]?.value;
  if (own !== undefined && own !== null) return own;
  return (key.startsWith(SAMPLER) ? together(entries)[key.slice(SAMPLER.length)] : null) ?? null;
}

/** What all chats have instead of the built-in value, or null. */
export function changedValue(entries: Entries, f: Field): unknown {
  const v = valueSet(entries, f.key);
  const builtIn = f.control === 'switch' ? false : f.builtIn;
  return typeof builtIn !== 'string' && v === builtIn ? null : v;
}

/** The changes that leave a place without a value of its own. */
export function unsetting(entries: Entries, key: string): Record<string, unknown> {
  const { [key.slice(SAMPLER.length)]: old, ...rest } = together(entries);
  if (!key.startsWith(SAMPLER) || old === undefined) return { [key]: null };
  return { [key]: null, samplers: Object.keys(rest).length ? rest : null };
}

/** The number a box with `typed` in it stands for; null when it is empty. */
export function typedNumber(f: Field, typed: string): number | null {
  const n = Number(typed);
  if (!typed.trim() || !Number.isFinite(n)) return null;
  const whole = f.step === 1 ? Math.trunc(n) : n;
  return Math.min(f.max ?? Infinity, Math.max(f.min ?? -Infinity, whole));
}

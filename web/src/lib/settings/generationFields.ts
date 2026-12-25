// SPDX-License-Identifier: AGPL-3.0-or-later
// The fields on Settings, Reply settings, in one place so the page, the help
// catalog test and the e2e test agree on what exists.

/** Built-in values used when a field is empty. They mirror the server:
 *  `DEFAULT_MAX_TOKENS` and the `lore_scan_depth` fallback in
 *  crates/rt-engine/src/prompt/options.rs, and `DEFAULT_BUDGET` in
 *  crates/rt-prompt/src/finish.rs. defaults.test.ts fails if they drift. */
export const BUILT_IN = { maxTokens: 300, scanDepth: 2, finishBudget: 40 } as const;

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
  { key: 'xtc_threshold', label: 'settings.generation.sampler.xtcThreshold', help: 'settings.generation.help.xtcThreshold', step: 0.01 },
  { key: 'xtc_probability', label: 'settings.generation.sampler.xtcProbability', help: 'settings.generation.help.xtcProbability', step: 0.01 },
  { key: 'mirostat', label: 'settings.generation.sampler.mirostat', help: 'settings.generation.help.mirostat', step: 1 },
  { key: 'mirostat_tau', label: 'settings.generation.sampler.mirostatTau', help: 'settings.generation.help.mirostatTau', step: 0.01 },
  { key: 'mirostat_eta', label: 'settings.generation.sampler.mirostatEta', help: 'settings.generation.help.mirostatEta', step: 0.01 },
  { key: 'seed', label: 'settings.generation.sampler.seed', help: 'settings.generation.help.seed', step: 1 },
] as const;

/** Every help key on the page, for the catalog test. */
export const HELP_KEYS = [
  'settings.generation.help.replyLength',
  'settings.generation.help.contextSize',
  ...SAMPLERS.map((s) => s.help),
  'settings.generation.help.scanDepth',
  'settings.generation.help.budget',
  'settings.generation.help.systemPrompt',
  'settings.generation.help.finishSentences',
  'settings.generation.help.finishBudget',
] as const;

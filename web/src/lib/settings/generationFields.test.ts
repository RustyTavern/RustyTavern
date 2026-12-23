// SPDX-License-Identifier: AGPL-3.0-or-later
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';
import { en } from '../i18n/en';
import { lookup } from '../i18n/format';
import { BUILT_IN, FINISH_BUDGET, HELP_KEYS, SAMPLERS } from './generationFields';

test('every field on the generation page has a help entry', () => {
  for (const k of HELP_KEYS) {
    const v = lookup(en, k);
    expect(typeof v === 'string' && v.length > 20, `${k} needs help text`).toBe(true);
  }
  expect(HELP_KEYS.length).toBe(SAMPLERS.length + 7);
});

test('shown built-in values match the server', () => {
  const prompt = join(dirname(fileURLToPath(import.meta.url)), '../../../../crates/rt-engine/src/prompt');
  expect(readFileSync(join(prompt, 'options.rs'), 'utf8')).toContain(`DEFAULT_MAX_TOKENS: u64 = ${BUILT_IN.maxTokens};`);
  expect(readFileSync(join(prompt, 'lore.rs'), 'utf8')).toMatch(new RegExp(`"lore_scan_depth"\\)\\s*\\.and_then\\(Value::as_u64\\)\\s*\\.unwrap_or\\(${BUILT_IN.scanDepth}\\)`));
});

test('the finishing budget matches the server', () => {
  const rs = readFileSync(join(dirname(fileURLToPath(import.meta.url)), '../../../../crates/rt-prompt/src/finish.rs'), 'utf8');
  expect(rs).toContain(`DEFAULT_BUDGET: u32 = ${BUILT_IN.finishBudget};`);
  expect(rs).toContain(`MIN_BUDGET: u32 = ${FINISH_BUDGET.min};`);
  expect(rs).toContain(`MAX_BUDGET: u32 = ${FINISH_BUDGET.max};`);
});

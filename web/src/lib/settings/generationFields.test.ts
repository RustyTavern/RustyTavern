// SPDX-License-Identifier: AGPL-3.0-or-later
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from 'vitest';
import { en } from '../i18n/en';
import { lookup } from '../i18n/format';
import { BUILT_IN, FIELDS, FINISH_BUDGET, SAMPLERS, SECTIONS, SYSTEM_PROMPT, typedNumber, unsetting, valueSet } from './generationFields';

test('every reply setting has a help entry and is on the page once', () => {
  for (const f of [...FIELDS, SYSTEM_PROMPT]) {
    const v = lookup(en, f.help);
    expect(typeof v === 'string' && v.length > 20, `${f.key} needs help text`).toBe(true);
  }
  expect(new Set(FIELDS.map((f) => f.key)).size).toBe(FIELDS.length);
  expect(FIELDS.filter((f) => f.key.startsWith('sampler.')).map((f) => f.key).sort()).toEqual(SAMPLERS.map((s) => `sampler.${s.key}`).sort());
  // The common ones have a line of help on the page.
  for (const f of SECTIONS.filter((s) => !s.fold).flatMap((s) => s.fields)) expect(f.short, f.key).toBeTruthy();
});

test('a sampler in the older object counts until it is reset', () => {
  const entries = {
    samplers: { value: { temperature: 0.7, min_p: 0.05 }, rev: 2 },
    'sampler.min_p': { value: 0.1, rev: 1 },
    max_tokens: { value: 250, rev: 1 },
  };
  expect(valueSet(entries, 'sampler.temperature')).toBe(0.7);
  expect(valueSet(entries, 'sampler.min_p')).toBe(0.1);
  expect(valueSet(entries, 'sampler.top_p')).toBeNull();
  expect(valueSet(entries, 'max_tokens')).toBe(250);
  expect(unsetting(entries, 'max_tokens')).toEqual({ max_tokens: null });
  expect(unsetting(entries, 'sampler.top_p')).toEqual({ 'sampler.top_p': null });
  expect(unsetting(entries, 'sampler.min_p')).toEqual({ 'sampler.min_p': null, samplers: { temperature: 0.7 } });
  expect(unsetting({ samplers: { value: { temperature: 0.7 }, rev: 1 } }, 'sampler.temperature')).toEqual({ 'sampler.temperature': null, samplers: null });
});

test('a typed number is held to what the setting takes', () => {
  const f = (key: string) => FIELDS.find((x) => x.key === key)!;
  expect(typedNumber(f('max_tokens'), '')).toBeNull();
  expect(typedNumber(f('max_tokens'), '0')).toBe(1);
  expect(typedNumber(f('max_tokens'), '120.7')).toBe(120);
  expect(typedNumber(f('finish_sentences_tokens'), '500')).toBe(100);
  expect(typedNumber(f('sampler.temperature'), '0.85')).toBe(0.85);
  expect(typedNumber(f('sampler.seed'), '-1')).toBe(-1);
  expect(typedNumber(f('sampler.dry_range'), '-1')).toBe(0);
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

test('the grammar fix limit matches the server', () => {
  const rs = readFileSync(join(dirname(fileURLToPath(import.meta.url)), '../../../../crates/rt-core/src/grammar.rs'), 'utf8');
  expect(rs).toContain(`DEFAULT_LIMIT: u32 = ${BUILT_IN.grammarLimit};`);
});

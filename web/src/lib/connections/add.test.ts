// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { Caps, Probed } from '../api/types';
import { capsSummary, createBody, defaultModel } from './add';

const caps = (over: Partial<Caps> = {}): Caps => ({
  kind: 'koboldcpp',
  model: 'mythomax-13b',
  version: '1.80',
  context_length: 8192,
  can_stream: true,
  can_abort: true,
  can_count_tokens: true,
  parallel: 1,
  ...over,
});
const probed = (over: Partial<Caps> = {}): Probed => ({ base_url: 'http://127.0.0.1:5001', caps: caps(over) });
const form = { url: '127.0.0.1:5001', name: '', model: '', apiKey: '' };

describe('capsSummary', () => {
  it('names the kind, model and context size', () => {
    expect(capsSummary(caps())).toBe(`KoboldCpp · mythomax-13b · ${(8192).toLocaleString()} tokens of context`);
  });
  it('leaves out what the server did not report and says when it cannot stream', () => {
    expect(capsSummary(caps({ model: null, context_length: null, can_stream: false }))).toBe('KoboldCpp · no streaming');
  });
});

describe('defaultModel', () => {
  it('prefers the loaded model, then the first listed one', () => {
    expect(defaultModel(caps({ models: ['a', 'b'] }))).toBe('mythomax-13b');
    expect(defaultModel(caps({ model: null, models: ['a', 'b'] }))).toBe('a');
    expect(defaultModel(caps({ model: null }))).toBe('');
  });
});

describe('createBody', () => {
  it('sends the checked address and kind, not the typed address', () => {
    expect(createBody('op1', form, probed())).toEqual({ op_id: 'op1', url: 'http://127.0.0.1:5001', kind: 'koboldcpp' });
  });
  it('trims the name and key and leaves empty ones out', () => {
    const body = createBody('op1', { ...form, name: '  Home  ', model: 'm', apiKey: ' sk-1 ' }, probed({ kind: 'openai_chat' }));
    expect(body).toEqual({ op_id: 'op1', url: 'http://127.0.0.1:5001', name: 'Home', model: 'm', api_key: 'sk-1', kind: 'openai_chat' });
    expect(createBody('op1', { ...form, name: '   ', apiKey: '  ' }, probed())).not.toHaveProperty('name');
  });
  it('falls back to the typed address when nothing was checked', () => {
    expect(createBody('op1', form, null)).toEqual({ op_id: 'op1', url: '127.0.0.1:5001' });
  });
});

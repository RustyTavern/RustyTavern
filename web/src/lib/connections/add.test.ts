// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import type { Caps, Probed } from '../api/types';
import { capsSummary, createBody, defaultModel, modelGone, modelOptions } from './add';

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
const form = { url: '127.0.0.1:5001', name: '', model: '', apiKey: '', adminPassword: '' };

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
    expect(defaultModel(caps({ kind: 'ollama', models: ['a', 'b'] }))).toBe('mythomax-13b');
    expect(defaultModel(caps({ kind: 'ollama', model: null, models: ['a', 'b'] }))).toBe('a');
    expect(defaultModel(caps({ model: null }))).toBe('');
  });
  it('picks nothing for KoboldCpp, whose files have other names than the loaded model', () => {
    expect(defaultModel(caps({ models: ['big.gguf'] }))).toBe('');
  });
});

describe('modelOptions', () => {
  it('offers what KoboldCpp can load, and whatever is loaded', () => {
    expect(modelOptions(caps({ admin: 'on', models: ['big.gguf', 'initial_model'] }))).toEqual([
      { value: '', label: 'Whatever is loaded' },
      { value: 'big.gguf', label: 'big.gguf' },
      { value: 'initial_model', label: 'The model KoboldCpp started with' },
    ]);
    expect(modelOptions(caps({ admin: 'off' }))).toEqual([]);
  });
  it('keeps a picked file that is not in the folder any more, also to undo it without the list', () => {
    expect(modelOptions(caps({ admin: 'on', models: ['a.gguf'] }), 'gone.gguf').map((o) => o.value)).toEqual(['', 'gone.gguf', 'a.gguf']);
    expect(modelOptions(caps({ admin: 'off' }), 'gone.gguf').map((o) => o.value)).toEqual(['', 'gone.gguf']);
  });
  it('lists the models of the others when there is a choice', () => {
    expect(modelOptions(caps({ kind: 'ollama', models: ['a', 'b'] }), 'a').map((o) => o.value)).toEqual(['a', 'b']);
    expect(modelOptions(caps({ kind: 'ollama', models: ['a'] }))).toEqual([]);
  });
  it('keeps a picked model that a llama.cpp router does not list any more', () => {
    const router = caps({ kind: 'llamacpp', router: true, models: ['a'] });
    expect(modelOptions(router, 'gone').map((o) => o.value)).toEqual(['gone', 'a']);
    expect(modelOptions(router, 'a')).toEqual([]);
  });
});

describe('a model that is gone', () => {
  const swapped = caps({ kind: 'openai', model: 'old', models: ['new'] });
  it('is known by the mark of a check, or by a list that is whole', () => {
    expect(modelGone(swapped)).toBe(true);
    expect(modelGone(caps({ kind: 'openai', model: 'new', models: ['new'] }))).toBe(false);
    const cut = Array.from({ length: 500 }, (_, i) => `m-${i}`);
    expect(modelGone(caps({ kind: 'openai', model: 'old', models: cut }))).toBe(false);
    expect(modelGone(caps({ kind: 'openai', model: 'old', models: cut, missing: true }))).toBe(true);
  });
  it('is not guessed where the list says less', () => {
    expect(modelGone(caps({ kind: 'openai', model: 'old' }))).toBe(false);
    expect(modelGone(caps({ kind: 'llamacpp', router: true, model: 'alias', models: ['a'] }))).toBe(false);
    expect(modelGone(caps({ model: 'loaded', models: ['a.gguf'] }))).toBe(false);
  });
  it('stays in the choice next to the listed one', () => {
    expect(modelOptions(swapped, 'old').map((o) => o.value)).toEqual(['old', 'new']);
  });
  it('a lone model is a choice only when asked for', () => {
    const one = caps({ kind: 'openai', model: 'a', models: ['a'] });
    expect(modelOptions(one, 'a')).toEqual([]);
    expect(modelOptions(one, 'a', true).map((o) => o.value)).toEqual(['a']);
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
  it('sends the admin password to KoboldCpp only', () => {
    const typed = { ...form, adminPassword: 'open' };
    expect(createBody('op1', typed, probed()).admin_password).toBe('open');
    expect(createBody('op1', typed, probed({ kind: 'ollama' }))).not.toHaveProperty('admin_password');
  });
  it('falls back to the typed address when nothing was checked', () => {
    expect(createBody('op1', form, null)).toEqual({ op_id: 'op1', url: '127.0.0.1:5001' });
  });
});

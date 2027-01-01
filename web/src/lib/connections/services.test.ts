// SPDX-License-Identifier: AGPL-3.0-or-later
import { describe, expect, it } from 'vitest';
import { backendName, canSwitchStyle } from '../api/backends';
import { addressFor, canPickService, preset, SERVICES } from './services';

describe('services', () => {
  it('lists every GEN-10 service, with an address or an example of one', () => {
    const names = SERVICES.map((s) => s.name);
    for (const n of ['NovelAI', 'AI Horde', 'Mistral', 'DeepSeek', 'xAI', 'Groq', 'vLLM', 'TabbyAPI']) expect(names).toContain(n);
    for (const s of SERVICES) expect(Boolean(s.url) !== Boolean(s.example), s.name).toBe(true);
    expect(names).toEqual([...names].sort((a, b) => a.localeCompare(b, 'en')));
  });
  it('fills in a fixed address and keeps a typed one', () => {
    const groq = preset('groq');
    expect(addressFor(groq, undefined, 'http://me')).toBe(groq?.url);
    expect(addressFor(preset('vllm'), groq, groq!.url!)).toBe('');
    expect(addressFor(preset('vllm'), undefined, 'http://me')).toBe('http://me');
    expect(addressFor(undefined, groq, 'http://proxy')).toBe('http://proxy');
  });
  it('names the service and offers the API style only where there are two', () => {
    expect(backendName({ kind: 'openai_chat', service: 'xai' })).toBe('xAI');
    expect(backendName({ kind: 'horde' })).toBe('AI Horde');
    expect(canSwitchStyle({ kind: 'openai_chat', service: 'groq' })).toBe(false);
    expect(canSwitchStyle({ kind: 'openai', service: 'vllm' })).toBe(true);
    expect(canSwitchStyle({ kind: 'openai' })).toBe(true);
  });
  it('lets the user pick one only where the address does not tell it', () => {
    expect(canPickService({ kind: 'openai', base_url: 'http://127.0.0.1:5001/v1/' })).toBe(true);
    expect(canPickService({ kind: 'openai_chat', base_url: 'https://openrouter.ai/api/v1/' })).toBe(false);
    expect(canPickService({ kind: 'openai_chat', base_url: 'https://api.mistral.ai/v1/' })).toBe(false);
    expect(canPickService({ kind: 'koboldcpp', base_url: 'http://127.0.0.1:5001/' })).toBe(false);
  });
});
